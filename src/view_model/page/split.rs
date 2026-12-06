//! A presentation-only pairing of original patch lines. Operations always
//! receive an original HunkLine, never text reconstructed from the two panes.
use super::{Item, ItemData, PageViewModel, Scroll, hash};

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub old: Option<Box<Item>>,
    pub new: Option<Box<Item>>,
    pub(crate) old_number: Option<u32>,
    pub(crate) new_number: Option<u32>,
}
impl Row {
    pub fn target(&self, new: bool) -> Option<&Item> {
        if new {
            self.new.as_deref().or(self.old.as_deref())
        } else {
            self.old.as_deref().or(self.new.as_deref())
        }
    }
}

fn same_source(a: &Item, b: &Item) -> bool {
    match (&a.data, &b.data) {
        (
            ItemData::HunkLine {
                diff: a,
                file_i: af,
                hunk_i: ah,
                line_i: al,
                ..
            },
            ItemData::HunkLine {
                diff: b,
                file_i: bf,
                hunk_i: bh,
                line_i: bl,
                ..
            },
        ) => std::rc::Rc::ptr_eq(a, b) && (af, ah, al) == (bf, bh, bl),
        _ => a.id == b.id,
    }
}

impl PageViewModel {
    pub(crate) fn install_items(&mut self, items: Vec<Item>) {
        if self.side_by_side {
            self.document.items = project(&items);
            self.unified_items = Some(items);
        } else {
            self.document.items = items;
        }
        self.document.reindex();
    }

    pub(crate) fn set_review_layout(&mut self, split: bool) {
        if self.side_by_side == split {
            return;
        }
        let gap = self.navigation.gap;
        let selected = self
            .document
            .items
            .get(self.navigation.cursor)
            .map(|item| {
                if let ItemData::SplitLine(row) = &item.data {
                    row.target(self.split_new).unwrap_or(item).clone()
                } else {
                    item.clone()
                }
            })
            .unwrap_or_default();
        let source = self
            .unified_items
            .take()
            .unwrap_or_else(|| std::mem::take(&mut self.document.items));
        self.side_by_side = split;
        self.install_items(source);
        self.navigation.cursor = self
            .document
            .items
            .iter()
            .position(|item| {
                if let ItemData::SplitLine(row) = &item.data {
                    [row.old.as_deref(), row.new.as_deref()]
                        .into_iter()
                        .flatten()
                        .any(|source| same_source(source, &selected))
                } else {
                    same_source(item, &selected)
                }
            })
            .unwrap_or(0);
        if let Some(Item {
            data: ItemData::SplitLine(row),
            ..
        }) = self.document.items.get(self.navigation.cursor)
        {
            self.split_new = row
                .new
                .as_deref()
                .is_some_and(|source| same_source(source, &selected));
        }
        self.viewport.scroll = Scroll {
            item_anchor: self.navigation.cursor,
            offset: 0,
        };
        self.navigation.gap = gap;
        self.invalidate();
        self.scroll_to_cursor();
    }

    pub(crate) fn select_review_side(&mut self, new: bool) {
        if let Some(Item {
            data: ItemData::SplitLine(row),
            ..
        }) = self.document.items.get(self.navigation.cursor)
            && (if new { &row.new } else { &row.old }).is_none()
        {
            return;
        }
        self.split_new = new;
        self.invalidate();
    }

    /// Returns true for a split body row, even if its clicked cell is empty.
    pub(crate) fn click_review_side(&mut self, x: u16, y: usize) -> bool {
        let Some(index) = self.item_at_row(y) else {
            return false;
        };
        let ItemData::SplitLine(row) = &self.document.items[index].data else {
            return false;
        };
        let divider = split_width(self.viewport.size.0).0 + 1;
        if x == divider {
            return true;
        }
        let new = x > divider;
        let target = if new { &row.new } else { &row.old };
        if target.as_ref().is_none_or(|item| item.unselectable) {
            return true;
        }
        self.move_cursor_to_viewport_line(y);
        self.split_new = new;
        self.invalidate();
        true
    }

    pub(crate) fn review_layout_label(&self) -> String {
        if !self.side_by_side {
            return String::new();
        }
        let side = if let Some(Item {
            data: ItemData::SplitLine(row),
            ..
        }) = self.document.items.get(self.navigation.cursor)
        {
            if row.target(self.split_new).is_some_and(|target| {
                row.new
                    .as_deref()
                    .is_some_and(|new| std::ptr::eq(target, new))
            }) {
                " · New"
            } else {
                " · Old"
            }
        } else {
            ""
        };
        format!("Side-by-side{side}")
    }
}

fn push_row(
    output: &mut Vec<Item>,
    old: Option<(Item, Option<u32>)>,
    new: Option<(Item, Option<u32>)>,
) {
    let prototype = old.as_ref().or(new.as_ref()).unwrap().0.clone();
    let row = Row {
        old_number: old.as_ref().and_then(|(_, line)| *line),
        new_number: new.as_ref().and_then(|(_, line)| *line),
        old: old.map(|(item, _)| Box::new(item)),
        new: new.map(|(item, _)| Box::new(item)),
    };
    let unselectable = [row.old.as_deref(), row.new.as_deref()]
        .into_iter()
        .flatten()
        .all(|item| item.unselectable);
    output.push(Item {
        id: hash((
            "split-line",
            row.old.as_ref().map(|i| i.id),
            row.new.as_ref().map(|i| i.id),
        )),
        unselectable,
        data: ItemData::SplitLine(row),
        ..prototype
    });
}

pub(crate) fn project(items: &[Item]) -> Vec<Item> {
    let mut output = Vec::with_capacity(items.len());
    let mut old_number = 0;
    let mut new_number = 0;
    let mut i = 0;
    while i < items.len() {
        let item = &items[i];
        if let ItemData::Hunk {
            diff,
            file_i,
            hunk_i,
        } = &item.data
        {
            let header = &diff.file_diffs[*file_i].hunks[*hunk_i].header;
            old_number = header.old_line_start;
            new_number = header.new_line_start;
        }
        let ItemData::HunkLine {
            diff,
            file_i,
            hunk_i,
            line_range,
            ..
        } = &item.data
        else {
            output.push(item.clone());
            i += 1;
            continue;
        };
        let text = &diff.hunk_content(*file_i, *hunk_i)[line_range.clone()];
        if text.starts_with(' ') {
            push_row(
                &mut output,
                Some((item.clone(), Some(old_number))),
                Some((item.clone(), Some(new_number))),
            );
            old_number += 1;
            new_number += 1;
            i += 1;
            continue;
        }
        let mut old = Vec::new();
        let mut new = Vec::new();
        let mut was_old = false;
        while let Some(item) = items.get(i) {
            let ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_range,
                ..
            } = &item.data
            else {
                break;
            };
            let text = &diff.hunk_content(*file_i, *hunk_i)[line_range.clone()];
            if text.starts_with(' ') {
                break;
            }
            if text.starts_with('-') {
                old.push((item.clone(), Some(old_number)));
                old_number += 1;
                was_old = true;
            } else if text.starts_with('+') {
                new.push((item.clone(), Some(new_number)));
                new_number += 1;
                was_old = false;
            } else if was_old {
                old.push((item.clone(), None));
            } else {
                new.push((item.clone(), None));
            }
            i += 1;
        }
        let mut old = old.into_iter();
        let mut new = new.into_iter();
        loop {
            match (old.next(), new.next()) {
                (None, None) => break,
                (a, b) => push_row(&mut output, a, b),
            }
        }
    }
    output
}

pub(crate) fn split_width(width: u16) -> (u16, u16) {
    let available = width.saturating_sub(2);
    (available / 2, available - available / 2)
}

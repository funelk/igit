//! One bounded viewport projection for drawing, hit testing, and lazy demand.
use super::PageViewModel;

impl PageViewModel {
    pub(crate) fn group_at_viewport_row(&self, row: usize) -> Option<usize> {
        if self.config.general.legacy_ui {
            return None;
        }
        let item = self.document.items.get(self.item_at_row(row)?)?;
        self.content
            .groups()
            .iter()
            .position(|(id, _)| *id == item.id)
    }

    pub(crate) fn scroll_anchor(&self) -> usize {
        self.viewport.scroll.item_anchor
    }

    pub(crate) fn sticky_commit_caption(&self) -> Option<String> {
        if self.viewport.scroll.item_anchor == 0 {
            return None;
        }
        let summary = self.content.detail()?.commit_summary()?;
        Some(format!(
            " commit {}  {}",
            summary.hash.get(..8).unwrap_or(&summary.hash),
            summary.summary
        ))
    }

    fn is_blame(&self) -> bool {
        matches!(
            self.document.items.first().map(|item| &item.data),
            Some(crate::view_model::document::item::ItemData::Header(
                crate::view_model::document::item::SectionHeader::Blame(..)
            ))
        )
    }

    pub(crate) fn sticky_header_budget(&self) -> usize {
        if !self.config.general.legacy_ui && self.is_blame() && self.size().1 >= 5 {
            return 2;
        }
        let count = self.content.groups().len();
        if !self.config.general.legacy_ui && count > 1 && self.size().1 as usize >= count + 3 {
            count
        } else if !self.config.general.legacy_ui
            && self.size().1 >= 4
            && self
                .content
                .detail()
                .and_then(|view| view.commit_summary())
                .is_some()
        {
            1
        } else {
            0
        }
    }

    pub(crate) fn viewport_rows(&self) -> std::vec::IntoIter<(usize, usize)> {
        self.project_viewport().0.into_iter()
    }

    pub(super) fn demand_viewport_indices(&self) -> Vec<usize> {
        let (rows, pinned) = self.project_viewport();
        rows.into_iter()
            .map(|(index, _)| index)
            .filter(|index| !pinned.contains(index))
            .collect()
    }

    fn project_viewport(&self) -> (Vec<(usize, usize)>, Vec<usize>) {
        let height = self.size().1 as usize;
        if self.sticky_header_budget() == 0 {
            return (self.raw_viewport_rows(height).collect(), Vec::new());
        }
        if self.is_blame()
            || self
                .content
                .detail()
                .and_then(|view| view.commit_summary())
                .is_some()
        {
            let header_rows = if self.is_blame() { 2 } else { 1 };
            if self.viewport.scroll.item_anchor == 0 {
                return (self.raw_viewport_rows(height).collect(), Vec::new());
            }
            let mut rows = vec![(0, 0)];
            rows.extend(
                self.raw_viewport_rows(height - header_rows)
                    .map(|(index, row)| (index, row + header_rows)),
            );
            return (rows, vec![0]);
        }
        let headers: Vec<_> = self
            .content
            .groups()
            .iter()
            .filter_map(|(id, _)| self.document.headings.get(id).copied())
            .collect();
        let split = headers.partition_point(|&i| i < self.viewport.scroll.item_anchor);
        let top = &headers[..split];
        let remaining = &headers[split..];
        let mut bottom_count = 0;
        // Reserving bottom titles can push another title out of the body.
        // Each pass either converges or adds a header: bounded by group count.
        let (body, bottom) = loop {
            let body_height = height.saturating_sub(top.len() + bottom_count);
            let body: Vec<_> = self.raw_viewport_rows(body_height).collect();
            let last = body.last().map(|&(index, _)| index);
            let bottom: Vec<_> = remaining
                .iter()
                .copied()
                .filter(|&index| last.is_none_or(|last| index > last))
                .collect();
            if bottom.len() == bottom_count {
                break (body, bottom);
            }
            bottom_count = bottom.len();
        };
        let mut rows: Vec<_> = top
            .iter()
            .copied()
            .enumerate()
            .map(|(row, i)| (i, row))
            .collect();
        rows.extend(body.into_iter().map(|(i, row)| (i, row + top.len())));
        rows.extend(
            bottom
                .iter()
                .copied()
                .enumerate()
                .map(|(row, i)| (i, height - bottom.len() + row)),
        );
        (rows, top.iter().chain(bottom.iter()).copied().collect())
    }
}

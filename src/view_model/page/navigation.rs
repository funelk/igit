//! Selection ownership. A vanished target is represented by an explicit gap.
use super::{Item, SearchDirection, SelectionChange, document::Document};
#[derive(Default)]
pub(super) struct Navigation {
    pub cursor: usize,
    pub gap: bool,
    pub gap_reason: Option<SelectionChange>,
    pub nothing: Item,
}

impl Navigation {
    /// Inspect each candidate once, starting after the selection and wrapping.
    pub fn find_match(
        &self,
        len: usize,
        direction: SearchDirection,
        mut matches: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        if len == 0 {
            return None;
        }
        let cursor = self.cursor.min(len - 1);
        match direction {
            SearchDirection::Forward => (cursor + 1..len)
                .chain(0..=cursor)
                .find(|&item| matches(item)),
            SearchDirection::Backward => (0..cursor)
                .rev()
                .chain((cursor..len).rev())
                .find(|&item| matches(item)),
        }
    }

    /// Group navigation uses the materialized document's section index.
    pub fn switch_group(&mut self, document: &Document, previous: bool) -> bool {
        use crate::view_model::document::item::{ItemData, SectionHeader};
        let mut groups = document.top_level_sections.iter().copied().filter(|&i| {
            !matches!(
                document.items[i].data,
                ItemData::Header(SectionHeader::OnBranch(_) | SectionHeader::NoBranch)
            )
        });
        let target = if previous {
            groups
                .clone()
                .rev()
                .find(|&i| i < self.cursor)
                .or_else(|| groups.next_back())
        } else {
            groups
                .clone()
                .find(|&i| i > self.cursor)
                .or_else(|| groups.next())
        };
        if let Some(target) = target {
            self.cursor = target;
            self.gap = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{Navigation, SearchDirection};
    #[test]
    fn search_wraps_once_in_each_direction() {
        let navigation = Navigation {
            cursor: 2,
            ..Default::default()
        };
        for (direction, expected) in [
            (SearchDirection::Forward, vec![3, 0, 1, 2]),
            (SearchDirection::Backward, vec![1, 0, 3, 2]),
        ] {
            let mut visited = Vec::new();
            assert_eq!(
                navigation.find_match(4, direction, |i| {
                    visited.push(i);
                    false
                }),
                None
            );
            assert_eq!(visited, expected);
        }
        assert_eq!(
            navigation.find_match(0, SearchDirection::Forward, |_| panic!("empty document")),
            None
        );
        assert_eq!(
            navigation.find_match(1, SearchDirection::Backward, |_| true),
            Some(0)
        );
        assert_eq!(
            navigation.find_match(4, SearchDirection::Forward, |i| i == 0),
            Some(0)
        );
    }
}

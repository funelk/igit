//! Collapse policy and user overrides share a single owner.
use super::{FoldMode, Item, ItemData};
use std::collections::{HashMap, HashSet};
pub(super) struct Folding {
    collapsed: HashSet<u64>,
    mode: FoldMode,
    overrides: HashMap<u64, bool>,
}
impl Folding {
    pub fn new(collapsed: HashSet<u64>) -> Self {
        Self {
            collapsed,
            mode: FoldMode::Default,
            overrides: HashMap::new(),
        }
    }

    pub fn extend_defaults(&mut self, ids: impl IntoIterator<Item = u64>) {
        self.collapsed.extend(ids);
    }

    pub fn set_override(&mut self, id: u64, collapsed: bool) {
        self.overrides.insert(id, collapsed);
    }

    #[cfg(test)]
    pub fn mode(&self) -> FoldMode {
        self.mode
    }

    pub fn apply(&mut self, mode: FoldMode, group: Option<&[Item]>) {
        if let Some(items) = group {
            for item in items.iter().filter(|item| item.data.is_section()) {
                self.set_override(
                    item.id,
                    matches!(mode, FoldMode::Collapsed)
                        || matches!(mode, FoldMode::Files) && file_section(item),
                );
            }
        } else {
            self.mode = mode;
            self.overrides.clear();
        }
    }

    pub fn is_collapsed(&self, item: &Item, source_defaults: bool) -> bool {
        self.overrides
            .get(&item.id)
            .copied()
            .unwrap_or_else(|| match self.mode {
                FoldMode::Default => {
                    self.collapsed.contains(&item.id) || (source_defaults && item.default_collapsed)
                }
                FoldMode::Collapsed => item.data.is_section(),
                FoldMode::Expanded => false,
                FoldMode::Files => file_section(item),
            })
    }
}

fn file_section(item: &Item) -> bool {
    matches!(
        item.data,
        ItemData::Delta { .. }
            | ItemData::LazyFile { .. }
            | ItemData::DetailFile { .. }
            | ItemData::Hunk { .. }
    )
}

//! Coordination of repository-backed content and its capabilities.
use super::{Item, ItemData, PendingReview, hash};
use crate::view_model::document::DocumentChange;
use crate::view_model::groups::StatusGroup;
/// Exactly one repository-backed page model may own this document.
pub(crate) enum PageContent {
    Static,
    Blame(Box<crate::view_model::blame::BlameViewModel>),
    Status(Box<crate::view_model::status::StatusViewModel>),
    Refs(Box<crate::view_model::refs::RefsViewModel>),
    Graph(Box<crate::view_model::graph::GraphViewModel>),
    Detail(Box<crate::view_model::detail::DetailViewModel>),
}
impl PageContent {
    #[cfg(test)]
    pub(crate) fn blame(&self) -> Option<&crate::view_model::blame::BlameViewModel> {
        if let Self::Blame(view) = self {
            Some(view)
        } else {
            None
        }
    }

    pub(crate) fn status(&self) -> Option<&crate::view_model::status::StatusViewModel> {
        if let Self::Status(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub(crate) fn status_mut(&mut self) -> Option<&mut crate::view_model::status::StatusViewModel> {
        if let Self::Status(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub(crate) fn refs(&self) -> Option<&crate::view_model::refs::RefsViewModel> {
        if let Self::Refs(value) = self {
            Some(value)
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn graph(&self) -> Option<&crate::view_model::graph::GraphViewModel> {
        if let Self::Graph(value) = self {
            Some(value)
        } else {
            None
        }
    }

    pub(crate) fn detail(&self) -> Option<&crate::view_model::detail::DetailViewModel> {
        if let Self::Detail(value) = self {
            Some(value)
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn detail_mut(&mut self) -> Option<&mut crate::view_model::detail::DetailViewModel> {
        if let Self::Detail(value) = self {
            Some(value)
        } else {
            None
        }
    }
}

pub(super) enum ContentTarget {
    File(String, u32),
    Blame(u32),
}
pub(super) struct ContentUpdate {
    pub document: DocumentChange,
    pub changed: bool,
    pub target: Option<ContentTarget>,
    pub focus_commit: bool,
}
pub(super) struct VisibleItem {
    pub item: Item,
    pub expanded: bool,
    pub visible: bool,
}
pub(super) struct PageDemand {
    pub nodes: Vec<VisibleItem>,
    pub review: Option<PendingReview>,
    pub required: Option<crate::repository::status::FileKey>,
    pub selected: Item,
}
impl PageContent {
    pub(super) fn title(&self) -> &'static str {
        match self {
            Self::Refs(_) => "Refs",
            Self::Graph(_) => "Commit graph",
            Self::Detail(_) => "Commit files",
            Self::Blame(_) => "Blame",
            _ => "Repository",
        }
    }

    pub(super) fn groups(&self) -> Vec<(u64, &'static str)> {
        match self {
            Self::Detail(view) => view.groups(),
            Self::Blame(_) => Vec::new(),
            Self::Graph(_) => vec![(hash("commit-graph"), "Commit graph")],
            Self::Refs(_) => ["Branches", "Remotes", "Tags"]
                .into_iter()
                .enumerate()
                .map(|(index, name)| (hash(("refs-group", index)), name))
                .collect(),
            Self::Status(_) => crate::view_model::groups::StatusGroup::MODERN
                .into_iter()
                .map(|group| (group.id(), group.label()))
                .collect(),
            Self::Static => crate::view_model::groups::StatusGroup::LEGACY
                .into_iter()
                .map(|group| (group.id(), group.label()))
                .collect(),
        }
    }

    pub(super) fn tree_supported(&self, group: u64) -> bool {
        match self {
            Self::Status(_) => {
                crate::view_model::status::StatusViewModel::group_supports_tree(group)
            }
            Self::Detail(view) => view.groups().iter().any(|(id, _)| *id == group),
            _ => false,
        }
    }

    pub(super) fn tree_for(&self, group: u64) -> bool {
        match self {
            Self::Status(view) => view.tree_for(group),
            Self::Detail(view) => view.tree_for(group),
            _ => false,
        }
    }

    pub(super) fn set_tree(&mut self, group: u64, tree: bool) -> Option<Vec<Item>> {
        if !self.tree_supported(group) {
            return None;
        }
        match self {
            Self::Status(view) => {
                view.set_group_tree(group, tree);
                Some(view.items())
            }
            Self::Detail(view) => {
                view.set_tree(group, tree);
                Some(view.items())
            }
            _ => None,
        }
    }

    pub(super) fn diff_supported(&self, group: Option<u64>) -> bool {
        matches!(self, Self::Detail(_))
            || matches!(self, Self::Status(_))
                && group.is_some_and(|id| {
                    [
                        StatusGroup::Changes.id(),
                        StatusGroup::Unstaged.id(),
                        StatusGroup::Staged.id(),
                    ]
                    .contains(&id)
                })
    }

    pub(super) fn full_diff(&self, group: Option<u64>) -> bool {
        match self {
            Self::Detail(view) => view.full_diff(),
            Self::Status(view) => group.is_some_and(|id| view.full_diff_for(id)),
            _ => false,
        }
    }

    pub(super) fn set_full_diff(&mut self, group: Option<u64>, full: bool) -> Option<Vec<Item>> {
        match self {
            Self::Detail(view) => {
                view.set_full_diff(full);
                Some(view.items())
            }
            Self::Status(view) => {
                view.set_full_diff(group?, full);
                Some(view.items())
            }
            _ => None,
        }
    }

    pub(super) fn poll(&mut self) -> ContentUpdate {
        let (changed, target, focus_commit) = match self {
            Self::Blame(view) => (
                view.poll(),
                view.take_target().map(ContentTarget::Blame),
                false,
            ),
            Self::Detail(view) => (
                view.poll(),
                view.take_target()
                    .map(|(file, line)| ContentTarget::File(file, line)),
                false,
            ),
            Self::Status(view) => (view.poll(), None, false),
            Self::Refs(view) => (view.poll(), None, false),
            Self::Graph(view) => (view.poll(), None, true),
            Self::Static => (false, None, false),
        };
        let document = if changed {
            match self {
                Self::Status(view) => view.take_document_update(),
                _ => self
                    .items()
                    .map_or(DocumentChange::Unchanged, DocumentChange::Replace),
            }
        } else {
            DocumentChange::Unchanged
        };
        ContentUpdate {
            document,
            changed,
            target,
            focus_commit: changed && focus_commit,
        }
    }

    fn items(&self) -> Option<Vec<Item>> {
        match self {
            Self::Status(view) => Some(view.items()),
            Self::Refs(view) => Some(view.items()),
            Self::Graph(view) => Some(view.items()),
            Self::Detail(view) => Some(view.items()),
            Self::Blame(view) => Some(view.items()),
            Self::Static => None,
        }
    }

    pub(super) fn suspend(&mut self) {
        match self {
            Self::Status(view) => view.suspend(),
            Self::Refs(view) => view.suspend(),
            Self::Graph(view) => view.suspend(),
            Self::Detail(view) => view.suspend(),
            Self::Blame(view) => view.suspend(),
            Self::Static => (),
        }
    }

    pub(super) fn activate(&mut self) {
        if let Self::Status(view) = self {
            view.resume();
        } else {
            self.request_refresh();
        }
    }

    pub(super) fn refresh(&mut self) -> Option<Vec<Item>> {
        self.request_refresh();
        self.items()
    }

    fn request_refresh(&mut self) {
        match self {
            Self::Status(view) => view.refresh(),
            Self::Refs(view) => view.refresh(),
            Self::Graph(view) => view.refresh(),
            Self::Detail(view) => view.refresh(),
            Self::Blame(view) => view.refresh(),
            Self::Static => (),
        }
    }

    pub(super) fn needs_viewport_demand(&self) -> bool {
        matches!(self, Self::Status(_) | Self::Detail(_))
    }

    pub(super) fn demand(&mut self, demand: PageDemand) -> bool {
        if let Self::Detail(view) = self {
            let mut ids = Vec::new();
            for node in &demand.nodes {
                if node.expanded
                    && matches!(
                        node.item.data,
                        ItemData::DetailFile { .. } | ItemData::Delta { .. }
                    )
                    && !ids.contains(&node.item.id)
                {
                    ids.push(node.item.id);
                }
            }
            if let Some(PendingReview::Detail { id, .. }) = demand.review {
                ids.retain(|key| *key != id);
                ids.insert(0, id);
            }
            view.demand(&ids);
            return false;
        }
        let Self::Status(view) = self else {
            return false;
        };
        let mut wanted = Vec::new();
        let mut graph_visible = false;
        for node in &demand.nodes {
            let item = &node.item;
            if node.visible {
                let path = match &item.data {
                    ItemData::Untracked(path)
                    | ItemData::UntrackedDirectory { path, .. }
                    | ItemData::ChangesDirectory { path, .. } => Some(path),
                    _ => None,
                };
                if let Some(key) = path.and_then(|path| view.stale_directory_for(path))
                    && !wanted.contains(&key)
                {
                    wanted.push(key);
                }
                graph_visible |= item.id == StatusGroup::Graph.id() && node.expanded
                    || matches!(item.data, ItemData::Commit { .. } | ItemData::GraphMore);
            }
            if !node.expanded {
                continue;
            }
            let key = match &item.data {
                ItemData::Untracked(path) => Some(crate::repository::status::FileKey {
                    path: path.clone(),
                    scope: crate::repository::status::FileScope::Untracked,
                }),
                ItemData::Delta { .. } => view.loaded_key(item.id),
                ItemData::LazyFile { key, .. } => Some(key.clone()),
                _ => None,
            };
            if let Some(key) = key
                && !wanted.contains(&key)
            {
                wanted.push(key);
            }
        }
        if let Some(PendingReview::Status { key, .. }) = demand.review {
            wanted.retain(|candidate| *candidate != key);
            wanted.insert(0, key);
        }
        if let Some(key) = demand.required {
            wanted.retain(|candidate| *candidate != key);
            wanted.insert(0, key);
        }
        let selected = demand.selected.id == StatusGroup::Graph.id()
            || matches!(
                demand.selected.data,
                ItemData::Commit { .. } | ItemData::GraphMore
            );
        let changed = view.demand_graph(graph_visible, selected);
        view.demand(wanted);
        changed
    }
}

impl PageContent {
    pub(super) fn has_default_file_folds(&self) -> bool {
        matches!(self, Self::Status(_) | Self::Detail(_))
    }

    pub(super) fn status_label(&self) -> String {
        match self {
            Self::Status(view) => view.status_label(),
            Self::Refs(view) => view.status_label(),
            Self::Graph(view) => view.status_label(),
            Self::Detail(view) => view.status_label(),
            Self::Blame(view) => view.status_label(),
            Self::Static => "Ready".into(),
        }
    }

    pub(super) fn target_current(&self, target: &ItemData) -> bool {
        match self {
            Self::Status(view) => view.target_current(target),
            Self::Refs(view) => view.ready(),
            Self::Graph(view) => view.ready(),
            Self::Detail(view) => view.ready() && !matches!(target, ItemData::DetailFile { .. }),
            Self::Blame(view) => view.ready(),
            Self::Static => true,
        }
    }

    pub(super) fn load_more_graph(&mut self) {
        match self {
            Self::Graph(view) => view.load_more(),
            Self::Status(view) => view.graph.load_more(),
            _ => (),
        }
    }

    pub(super) fn load_more_refs(&mut self, group: usize) -> Option<Vec<Item>> {
        if let Self::Refs(view) = self {
            view.load_more(group);
            Some(view.items())
        } else {
            None
        }
    }

    pub(super) fn refresh_group(&mut self, group: Option<u64>) -> Option<Vec<Item>> {
        if let Self::Status(view) = self
            && let Some(group) = group
        {
            view.refresh_group(group);
            return Some(view.items());
        }
        self.refresh()
    }
}

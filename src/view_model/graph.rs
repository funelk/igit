use crate::repository::history::HistoryScope;
use crate::repository::query::{QueryEvent, QueryHandle};
use crate::{
    Result,
    config::Config,
    repository::git::tree,
    view_model::document::item::ItemData,
    view_model::document::{self as items, Item},
    view_model::page::PageViewModel,
};
use regex::Regex;
use std::sync::Arc;

pub(crate) struct GraphViewModel {
    service: crate::repository::HistoryService,
    scope: HistoryScope,
    limit: usize,
    query: Option<QueryHandle<tree::HistoryBatch, usize>>,
    filter: Option<Regex>,
    rows: Vec<tree::TreeRow>,
    loaded: bool,
    replace_rows: bool,
    loading: bool,
    more: bool,
    error: Option<String>,
    retry: super::query_retry::QueryRetry,
    notice: Option<String>,
}

pub(crate) fn create(
    layout: std::rc::Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    history_service: crate::repository::HistoryService,
    size: (u16, u16),
    scope: HistoryScope,
    limit: usize,
    filter: Option<Regex>,
) -> Result<PageViewModel> {
    if history_service.is_closed() {
        return Err(crate::error::Error::MutationRejected(
            "Repository context is closed".into(),
        ));
    }
    let mut view = GraphViewModel::new(history_service, scope, limit, filter);
    let initial = view.items();
    let mut page = PageViewModel::new(layout, config, size, Box::new(move || Ok(initial.clone())))?;
    view.refresh();
    page.content = crate::view_model::page::PageContent::Graph(Box::new(view));
    Ok(page)
}

impl GraphViewModel {
    pub(crate) fn new(
        service: crate::repository::HistoryService,
        scope: HistoryScope,
        limit: usize,
        filter: Option<Regex>,
    ) -> Self {
        Self {
            service,
            scope,
            limit: limit.max(1),
            query: None,
            filter,
            rows: vec![],
            loaded: false,
            replace_rows: true,
            loading: false,
            more: false,
            error: None,
            retry: Default::default(),
            notice: None,
        }
    }

    pub(crate) fn suspend(&mut self) {
        self.retry.reset();
        self.query = None;
        self.loading = false;
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.loading
    }

    pub(crate) fn inline_items(&self) -> Vec<Item> {
        self.items()
            .into_iter()
            .filter(|item| item.id != items::hash("graph-scope"))
            .map(|mut item| {
                if item.id == items::hash("commit-graph") {
                    item.id = items::hash("status_graph");
                    item.data = ItemData::GroupTitle {
                        name: "Graph",
                        count: self.title_count(),
                    };
                } else {
                    item.depth = item.depth.max(1);
                }
                item
            })
            .collect()
    }

    pub fn refresh(&mut self) {
        self.retry.reset();
        self.query = None;
        self.loading = true;
        self.error = None;
        self.notice = None;
        // Retain the old projection until the refreshed window arrives.
        self.replace_rows = true;
        self.loaded = false;
        self.more = false;
        let mut lanes = Vec::new();
        let result = self.service.query_projected(
            self.scope.clone(),
            self.filter.clone(),
            self.limit.max(self.rows.len()),
            move |batch| {
                let mut rendered = Vec::with_capacity(batch.rows.len());
                for row in std::mem::take(&mut batch.rows) {
                    let next = compact_batch(vec![row], &mut lanes);
                    if lanes.len() > 256 {
                        batch.more = false;
                        batch.notice =
                            Some("Graph truncated: more than 256 simultaneous lanes".into());
                        break;
                    }
                    rendered.extend(next);
                }
                batch.rows = rendered;
            },
        );
        match result {
            Ok(query) => self.query = Some(query),
            Err(error) if self.retry.defer(&error) => (),
            Err(error) => {
                self.loading = false;
                self.error = Some(error.to_string());
            }
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.retry.ready() {
            self.refresh();
            return true;
        }
        let result = match self.query.as_mut().map(QueryHandle::try_next) {
            Some(Ok(Some(QueryEvent::Batch(batch)))) => Ok(batch),
            Some(Err(error)) => Err(error),
            Some(Ok(Some(QueryEvent::Finished))) => {
                self.query = None;
                return false;
            }
            _ => return false,
        };
        self.apply_result(result);
        true
    }

    fn apply_result(
        &mut self,
        result: Result<tree::HistoryBatch, crate::repository::query::QueryError>,
    ) {
        self.loading = false;
        match result {
            Ok(batch) => {
                if self.replace_rows {
                    self.rows.clear();
                    self.replace_rows = false;
                }
                self.more = batch.more;
                self.rows.extend(batch.rows);
                self.error = None;
                self.notice = batch.notice;
                self.loaded = true;
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.more = false;
                self.query = None;
            }
        }
    }

    pub fn ready(&self) -> bool {
        self.loaded && !self.loading
    }

    pub fn status_label(&self) -> String {
        if self.error.is_some() {
            "Graph error · g r retry".into()
        } else if self.loading {
            "Loading graph…".into()
        } else if self.notice.is_some() {
            "Graph limited · narrow scope".into()
        } else {
            "Ready".into()
        }
    }

    fn title_count(&self) -> Option<usize> {
        (self.loaded || self.error.is_some()).then_some(self.rows.len())
    }

    pub fn load_more(&mut self) {
        if !self.loading
            && self.more
            && self
                .query
                .as_ref()
                .is_some_and(|query| query.request(256).is_ok())
        {
            self.loading = true;
        }
    }

    pub fn items(&self) -> Vec<Item> {
        let count = self.rows.iter().filter(|row| row.commit.is_some()).count();
        let mut output = vec![
            Item {
                id: items::hash("commit-graph"),
                data: ItemData::GroupTitle {
                    name: "Commit graph",
                    count: (self.loaded || self.error.is_some()).then_some(count),
                },
                ..Item::default()
            },
            Item {
                id: items::hash("graph-scope"),
                depth: 1,
                unselectable: true,
                data: ItemData::ScopeLabel(self.scope.label()),
                ..Item::default()
            },
        ];
        output.extend(self.rows.iter().cloned().enumerate().map(row_to_item));
        if self.more {
            output.push(Item {
                id: items::hash("graph-more"),
                depth: 1,
                data: ItemData::GraphMore,
                ..Item::default()
            });
        }
        if self.loaded && self.rows.is_empty() {
            output.push(Item {
                data: ItemData::Raw("No commits found".into()),
                unselectable: true,
                depth: 1,
                ..Item::default()
            });
        }
        if let Some(notice) = &self.notice {
            output.push(Item {
                id: items::hash("graph-notice"),
                depth: 1,
                unselectable: true,
                data: ItemData::Raw(notice.clone()),
                ..Item::default()
            });
        }
        if let Some(error) = &self.error {
            output.push(Item {
                depth: 1,
                unselectable: true,
                id: items::hash("graph-error"),
                data: ItemData::Error(error.clone()),
                ..Item::default()
            });
        }
        output
    }
}

/// Turns a tree row into a page item. Commit rows are selectable; the
/// graph-only rows (merge branches, collapses) are unselectable padding.
pub(crate) fn row_to_item((i, row): (usize, tree::TreeRow)) -> Item {
    match row.commit {
        Some(entry) => {
            let commit = entry.commit;
            Item {
                id: items::hash(commit.oid.clone()),
                depth: 1,
                data: ItemData::Commit {
                    graph: row.graph,
                    oid: commit.oid,
                    short_id: commit.short_id,
                    associated_references: entry.associated_references,
                    summary: commit.summary,
                    author: commit.author,
                    age: crate::view_model::format::short_age(commit.authored_at),
                },
                ..Default::default()
            }
        }
        None => Item {
            id: items::hash(format!("graph-{i}-{}", row.graph)),
            depth: 1,
            unselectable: true,
            data: ItemData::Raw(row.graph),
            ..Default::default()
        },
    }
}

/// Keep stable lanes and route merge edges on the commit row itself. No extra
/// ASCII padding rows, and no diagonal lane expansion between commits.
#[cfg(test)]
fn compact_rows(rows: Vec<tree::TreeRow>) -> Vec<tree::TreeRow> {
    use std::collections::HashSet;
    let visible: HashSet<_> = rows
        .iter()
        .filter_map(|r| r.commit.as_ref().map(|c| c.oid.clone()))
        .collect();
    let rows = rows
        .into_iter()
        .map(|mut row| {
            if let Some(commit) = &mut row.commit {
                commit.parents.retain(|p| visible.contains(p));
            }
            row
        })
        .collect();
    compact_batch(rows, &mut Vec::new())
}

fn compact_batch(rows: Vec<tree::TreeRow>, lanes: &mut Vec<Option<String>>) -> Vec<tree::TreeRow> {
    let commits: Vec<_> = rows.into_iter().filter_map(|row| row.commit).collect();
    let mut output = Vec::with_capacity(commits.len());
    for commit in commits {
        let column = lanes
            .iter()
            .position(|oid| oid.as_deref() == Some(commit.oid.as_str()))
            .or_else(|| lanes.iter().position(Option::is_none))
            .unwrap_or(lanes.len());
        if column == lanes.len() {
            lanes.push(None);
        }
        let before = lanes.clone();
        lanes[column] = None;
        let parents: Vec<_> = commit.parents.iter().collect();
        let mut targets = Vec::new();
        for (index, parent) in parents.iter().enumerate() {
            let target = lanes
                .iter()
                .position(|oid| oid.as_ref() == Some(*parent))
                .unwrap_or_else(|| {
                    let free = if index == 0 {
                        Some(column)
                    } else {
                        lanes.iter().position(Option::is_none)
                    };
                    let target = free.unwrap_or(lanes.len());
                    if target == lanes.len() {
                        lanes.push(None);
                    }
                    lanes[target] = Some((*parent).clone());
                    target
                });
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        let width = before.len().max(lanes.len()).max(column + 1);
        let mut cells = vec![' '; width * 2];
        for (lane, oid) in before.iter().enumerate() {
            if oid.is_some() && lane != column {
                cells[lane * 2] = '│';
            }
        }
        for target in targets.iter().copied().filter(|target| *target != column) {
            for (x, cell) in cells
                .iter_mut()
                .enumerate()
                .take(column.max(target) * 2)
                .skip(column.min(target) * 2 + 1)
            {
                *cell = if x % 2 == 0 && lanes.get(x / 2).is_some_and(Option::is_some) {
                    if before.get(x / 2).is_some_and(Option::is_some) {
                        '┼'
                    } else {
                        '┬'
                    }
                } else {
                    '─'
                };
            }
            let existing = before.get(target).is_some_and(Option::is_some);
            cells[target * 2] = match (target > column, existing) {
                (true, true) => '┤',
                (false, true) => '├',
                (true, false) => '╮',
                (false, false) => '╭',
            };
        }
        cells[column * 2] = if commit.parents.len() > 1 {
            '◉'
        } else {
            '○'
        };
        output.push(tree::TreeRow {
            graph: cells.into_iter().collect(),
            commit: Some(commit),
        });
        while lanes.last().is_some_and(Option::is_none) {
            lanes.pop();
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{GraphViewModel, HistoryScope, ItemData, compact_batch, compact_rows, tree};
    fn commit(oid: &str, parents: &[&str]) -> tree::TreeRow {
        tree::TreeRow {
            graph: String::new(),
            commit: Some(crate::repository::history::HistoryEntry {
                commit: crate::repository::commit::CommitSummary {
                    oid: oid.into(),
                    short_id: oid.into(),
                    summary: oid.into(),
                    author: "Author".into(),
                    authored_at: git2::Time::new(0, 0),
                },
                parents: parents.iter().map(|p| (*p).into()).collect(),
                associated_references: vec![],
            }),
        }
    }

    #[test]
    fn failed_graph_ends_loading_and_label_notices_keep_successful_rows_usable() {
        let dir = temp_dir::TempDir::new().unwrap();
        let _repo = git2::Repository::init(dir.path()).unwrap();
        let context = crate::repository::RepositoryContext::open(dir.path()).unwrap();
        let mut model =
            GraphViewModel::new(context.history().clone(), HistoryScope::Head, 10, None);
        model.loading = true;
        model.apply_result(Err("History query failed".into()));
        assert!(!model.is_loading());
        assert!(!model.ready());
        assert!(matches!(
            model.inline_items()[0].data,
            ItemData::GroupTitle { count: Some(0), .. }
        ));
        assert!(
            !model
                .items()
                .iter()
                .any(|i| matches!(&i.data, ItemData::Raw(text) if text == "No commits found"))
        );
        model.apply_result(Ok(tree::HistoryBatch {
            rows: vec![commit("tip", &[])],
            more: true,
            notice: Some("Graph labels limited; commit history is still shown".into()),
        }));
        assert!(model.ready());
        assert!(model.error.is_none());
        assert!(model.more);
        assert!(matches!(
            model.inline_items()[0].data,
            ItemData::GroupTitle { count: Some(1), .. }
        ));
        assert!(
            model
                .items()
                .iter()
                .any(|i| matches!(&i.data, ItemData::Raw(text) if text.contains("labels limited")))
        );
        assert!(
            !model
                .items()
                .iter()
                .any(|i| matches!(i.data, ItemData::Error(_)))
        );
    }

    #[test]
    fn compact_graph_routes_fork_and_join_on_commit_rows() {
        let rows = compact_rows(vec![
            commit("merge", &["left", "right"]),
            commit("left", &["root"]),
            commit("right", &["root"]),
            commit("root", &[]),
        ]);
        assert_eq!(rows.len(), 4);
        assert!(rows[0].graph.starts_with("◉─╮"));
        assert!(rows[1].graph.contains('│'));
        assert!(rows[2].graph.starts_with("├─○"));
        assert!(rows.iter().all(|row| row.commit.is_some()));
    }

    #[test]
    fn incremental_layout_keeps_lanes_across_pages() {
        let rows = vec![
            commit("merge", &["left", "right"]),
            commit("left", &["root"]),
            commit("right", &["root"]),
            commit("root", &[]),
        ];
        let expected = compact_batch(rows.clone(), &mut Vec::new());
        let mut lanes = Vec::new();
        let first = compact_batch(rows[..2].to_vec(), &mut lanes);
        let second = compact_batch(rows[2..].to_vec(), &mut lanes);
        let actual: Vec<_> = first.into_iter().chain(second).map(|r| r.graph).collect();
        assert_eq!(
            actual,
            expected.into_iter().map(|r| r.graph).collect::<Vec<_>>()
        );
        assert!(lanes.is_empty());
    }

    #[test]
    fn unrelated_roots_reuse_lanes_without_diagonal_growth() {
        let rows = compact_rows((0..100).map(|i| commit(&i.to_string(), &[])).collect());
        assert_eq!(rows.len(), 100);
        assert!(rows.iter().all(|row| row.graph == "○ "));
    }
}

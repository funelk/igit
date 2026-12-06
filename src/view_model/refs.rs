use crate::repository::refs::{NAMES, PAGE, Row};
use crate::repository::{
    query::QueryEvent,
    refs::{RefGroup, RefsQuery},
};
use crate::{
    Result,
    config::Config,
    view_model::document::item::ItemData,
    view_model::document::{self as items, Item},
    view_model::page::PageViewModel,
};
use std::sync::Arc;
#[cfg(test)]
use std::thread;

pub(crate) struct RefsViewModel {
    service: crate::repository::RefsService,
    rows: [Vec<Row>; 3],
    refresh_rows: Option<([Vec<Row>; 3], [bool; 3])>,
    more: [bool; 3],
    pending: usize,
    loaded: bool,
    loading: bool,
    error: Option<String>,
    retry: super::query_retry::QueryRetry,
    query: Option<RefsQuery>,
}

pub(crate) fn create(
    layout: std::rc::Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    refs_service: crate::repository::RefsService,
    size: (u16, u16),
) -> Result<PageViewModel> {
    if refs_service.is_closed() {
        return Err(crate::error::Error::MutationRejected(
            "Repository context is closed".into(),
        ));
    }
    let mut view = RefsViewModel {
        service: refs_service,
        rows: std::array::from_fn(|_| vec![]),
        refresh_rows: None,
        more: [false; 3],
        pending: 0,
        loaded: false,
        loading: true,
        error: None,
        retry: Default::default(),
        query: None,
    };
    let initial = view.items();
    let mut page = PageViewModel::new(layout, config, size, Box::new(move || Ok(initial.clone())))?;
    view.refresh();
    page.content = crate::view_model::page::PageContent::Refs(Box::new(view));
    Ok(page)
}

impl RefsViewModel {
    pub(crate) fn suspend(&mut self) {
        self.retry.reset();
        self.query = None;
        self.loading = false;
    }

    pub fn refresh(&mut self) {
        self.retry.reset();
        self.query = None;
        let initial_limits =
            std::array::from_fn::<_, 3, _>(|group| self.rows[group].len().max(PAGE));
        // Retain the bounded previous window until all refreshed groups arrive.
        // Each generation is capped at MAX_BYTES; refresh metadata peaks at
        // 8 MiB (old + new), without retaining any unrequested references.
        self.refresh_rows = Some((std::array::from_fn(|_| vec![]), [false; 3]));
        self.pending = 3;
        self.loaded = false;
        self.loading = true;
        self.error = None;
        match self.service.query_window(initial_limits) {
            Ok(query) => self.query = Some(query),
            Err(error) if self.retry.defer(&error) => (),
            Err(error) => {
                self.loading = false;
                self.pending = 0;
                self.refresh_rows = None;
                self.error = Some(error.to_string());
            }
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.retry.ready() {
            self.refresh();
            return true;
        }
        let mut changed = false;
        for _ in 0..4 {
            let message = match self.query.as_mut().map(RefsQuery::try_next) {
                Some(Ok(Some(QueryEvent::Batch(batch)))) => Ok(batch),
                Some(Err(error)) => Err(error),
                Some(Ok(Some(QueryEvent::Finished))) => {
                    self.query = None;
                    break;
                }
                _ => break,
            };
            changed = true;
            match message {
                Ok(batch) => {
                    if let Some((rows, more)) = &mut self.refresh_rows {
                        rows[batch.group].extend(batch.rows);
                        more[batch.group] = batch.more;
                    } else {
                        self.rows[batch.group].extend(batch.rows);
                        self.more[batch.group] = batch.more;
                    }
                    self.pending = self.pending.saturating_sub(1);
                    self.loading = self.pending != 0;
                    self.loaded = !self.loading;
                    if !self.loading
                        && let Some((rows, more)) = self.refresh_rows.take()
                    {
                        self.rows = rows;
                        self.more = more;
                    }
                }
                Err(error) => {
                    self.loading = false;
                    self.pending = 0;
                    self.refresh_rows = None;
                    self.more = [false; 3];
                    self.error = Some(error.to_string());
                    self.query = None;
                }
            }
        }
        changed
    }

    pub fn ready(&self) -> bool {
        self.loaded && !self.loading
    }

    pub fn status_label(&self) -> String {
        if self.error.is_some() {
            "Refs incomplete · see details".into()
        } else if self.loading {
            "Loading refs…".into()
        } else {
            "Ready".into()
        }
    }

    pub fn load_more(&mut self, group: usize) {
        if group < 3
            && !self.loading
            && self.more[group]
            && self.query.as_ref().is_some_and(|query| {
                query
                    .request_more([RefGroup::Branches, RefGroup::Remotes, RefGroup::Tags][group])
                    .is_ok()
            })
        {
            self.pending = 1;
            self.loading = true;
        }
    }

    pub fn items(&self) -> Vec<Item> {
        let mut output = Vec::new();
        for (group, name) in NAMES.iter().enumerate() {
            if group != 0 {
                output.push(items::blank_line());
            }
            output.push(Item {
                id: items::hash(("refs-group", group)),
                data: if self.loading && self.rows[group].is_empty() {
                    ItemData::GroupTitle { name, count: None }
                } else {
                    ItemData::PagedGroupTitle {
                        name,
                        loaded: self.rows[group].len(),
                        more: self.more[group],
                        loading: self.loading,
                    }
                },
                ..Item::default()
            });
            for row in &self.rows[group] {
                output.push(Item {
                    id: items::hash(&row.name),
                    depth: 1,
                    data: ItemData::Reference {
                        prefix: match row.head_relation {
                            crate::repository::refs::HeadRelation::Current => "* ",
                            crate::repository::refs::HeadRelation::Detached => "? ",
                            crate::repository::refs::HeadRelation::Other => "  ",
                        },
                        kind: row.kind.clone(),
                    },
                    ..Item::default()
                });
            }
            if self.more[group] {
                output.push(Item {
                    id: items::hash(("refs-more", group)),
                    depth: 1,
                    data: ItemData::RefsMore { group },
                    ..Item::default()
                });
            }
        }
        if let Some(error) = &self.error {
            output.push(Item {
                id: items::hash("refs-error"),
                data: ItemData::Error(error.clone()),
                ..Item::default()
            });
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::{PAGE, RefsViewModel, thread};
    use crate::repository::refs::MAX_ROWS;
    use std::path::PathBuf;
    fn view(path: PathBuf) -> RefsViewModel {
        RefsViewModel {
            service: crate::repository::RefsService::new(
                std::sync::Arc::new(path),
                crate::repository::ReadScope::new(),
            ),
            rows: std::array::from_fn(|_| vec![]),
            refresh_rows: None,
            more: [false; 3],
            pending: 0,
            loaded: false,
            loading: false,
            error: None,
            retry: Default::default(),
            query: None,
        }
    }

    fn settle(view: &mut RefsViewModel) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while view.loading {
            view.poll();
            assert!(
                std::time::Instant::now() < deadline,
                "refs worker timed out"
            );
            thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn refs_metadata_is_paged_and_refresh_preserves_the_previous_bounded_window() {
        let dir = temp_dir::TempDir::new().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let tree_id = repo.treebuilder(None).unwrap().write().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        let sig = git2::Signature::now("Test", "test@example.com").unwrap();
        let id = repo.commit(None, &sig, &sig, "root", &tree, &[]).unwrap();
        for n in 0..405 {
            repo.reference(&format!("refs/heads/branch-{n:04}"), id, false, "test")
                .unwrap();
        }
        let mut view = view(repo.path().to_path_buf());
        view.refresh();
        settle(&mut view);
        assert_eq!(view.rows[0].len(), PAGE);
        assert!(view.more[0]);
        assert!(view.rows[1].is_empty());
        view.load_more(0);
        settle(&mut view);
        assert_eq!(view.rows[0].len(), PAGE * 2);
        view.load_more(0);
        settle(&mut view);
        assert_eq!(view.rows[0].len(), 405);
        assert!(!view.more[0]);
        let unique: std::collections::HashSet<_> = view.rows[0].iter().map(|r| &r.name).collect();
        assert_eq!(unique.len(), 405);
        let original_ids: Vec<_> = view.items().into_iter().map(|item| item.id).collect();
        view.refresh();
        assert_eq!(view.rows[0].len(), 405);
        assert!(
            !view.ready(),
            "the retained snapshot cannot authorize mutations during refresh"
        );
        assert_eq!(
            view.items()
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            original_ids
        );
        assert!(view.refresh_rows.is_some());
        settle(&mut view);
        assert!(view.refresh_rows.is_none());
        assert!(view.ready());
        assert_eq!(view.rows[0].len(), 405);
    }

    #[test]
    fn refs_budget_is_explicit_and_does_not_retain_all_metadata() {
        let dir = temp_dir::TempDir::new().unwrap();
        let repo = git2::Repository::init_bare(dir.path()).unwrap();
        let tree_id = repo.treebuilder(None).unwrap().write().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        let sig = git2::Signature::now("Test", "test@example.com").unwrap();
        let id = repo.commit(None, &sig, &sig, "root", &tree, &[]).unwrap();
        for n in 0..MAX_ROWS + 1 {
            repo.reference(&format!("refs/heads/branch-{n:04}"), id, false, "test")
                .unwrap();
        }
        let mut view = view(repo.path().to_path_buf());
        view.refresh();
        settle(&mut view);
        while view.more[0] {
            view.load_more(0);
            settle(&mut view);
        }
        assert_eq!(view.rows[0].len(), MAX_ROWS);
        assert!(view.error.as_deref().unwrap().contains("metadata budget"));
    }
}

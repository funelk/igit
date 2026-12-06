//! Blame presentation consumes a repository-owned query. Syntax preparation is
//! deferred to a bounded worker after source loading, with readable plain rows.
use crate::{
    Result,
    config::Config,
    repository::{
        blame::{BlameBatch, BlameRequest},
        query::{QueryEvent, QueryHandle},
    },
    view_model::syntax as highlight,
    view_model::{
        document::{
            Item, hash,
            item::{BlameFile, ItemData, SectionHeader},
        },
        page::PageViewModel,
    },
};
use std::{
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
};
pub(crate) struct BlameViewModel {
    service: crate::repository::blame::BlameService,
    config: Arc<Config>,
    request: BlameRequest,
    query: Option<QueryHandle<BlameBatch>>,
    batches: Vec<Arc<BlameBatch>>,
    file: Rc<BlameFile>,
    loading: bool,
    replace: bool,
    error: Option<String>,
    retry: super::query_retry::QueryRetry,
    target: Option<u32>,
    cancel: Arc<AtomicBool>,
    syntax: Option<Receiver<highlight::BlameHighlights>>,
}
impl Drop for BlameViewModel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(crate) fn create(
    layout: Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    blame_service: crate::repository::blame::BlameService,
    size: (u16, u16),
    path: String,
    revision: Option<String>,
    target: Option<u32>,
) -> Result<PageViewModel> {
    if blame_service.is_closed() {
        return Err(crate::error::Error::MutationRejected(
            "Repository context is closed".into(),
        ));
    }
    let mut view = BlameViewModel {
        service: blame_service.clone(),
        config: config.clone(),
        request: BlameRequest {
            path: PathBuf::from(path),
            revision,
        },
        query: None,
        batches: Vec::new(),
        file: Rc::new(BlameFile { highlights: None }),
        loading: true,
        replace: true,
        error: None,
        retry: Default::default(),
        target,
        cancel: blame_service.token(),
        syntax: None,
    };
    let initial = view.items();
    let mut page = PageViewModel::new(layout, config, size, Box::new(move || Ok(initial.clone())))?;
    view.refresh();
    page.content = super::page::PageContent::Blame(Box::new(view));
    Ok(page)
}

impl BlameViewModel {
    pub(crate) fn suspend(&mut self) {
        self.retry.reset();
        self.query = None;
        self.loading = false;
        self.cancel.store(true, Ordering::Relaxed);
        self.syntax = None;
    }

    pub fn refresh(&mut self) {
        self.retry.reset();
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = self.service.token();
        self.syntax = None;
        self.loading = true;
        self.replace = true;
        self.error = None;
        match self.service.query(self.request.clone()) {
            Ok(query) => self.query = Some(query),
            Err(error) if self.retry.defer(&error) => (),
            Err(error) => {
                self.query = None;
                self.loading = false;
                self.error = Some(error.to_string());
            }
        }
    }

    pub fn ready(&self) -> bool {
        !self.loading && self.syntax.is_none()
    }

    pub fn status_label(&self) -> String {
        if self.error.is_some() {
            "Blame error · g r retry".into()
        } else if self.loading {
            "Loading blame…".into()
        } else if self.syntax.is_some() {
            "Preparing syntax…".into()
        } else {
            "Ready".into()
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.retry.ready() {
            self.refresh();
            return true;
        }
        let mut changed = false;
        for _ in 0..2 {
            let Some(query) = &mut self.query else {
                break;
            };
            match query.try_next() {
                Ok(Some(QueryEvent::Batch(batch))) => {
                    if self.replace {
                        self.batches.clear();
                        self.file = Rc::new(BlameFile { highlights: None });
                        self.replace = false;
                    }
                    self.batches.push(Arc::new(batch));
                    changed = true;
                }
                Ok(Some(QueryEvent::Finished)) => {
                    if self.replace {
                        self.batches.clear();
                        self.replace = false;
                    }
                    self.loading = false;
                    self.query = None;
                    self.prepare_syntax();
                    changed = true;
                    break;
                }
                Ok(None) => break,
                Err(error) => {
                    self.loading = false;
                    self.error = Some(error.to_string());
                    self.query = None;
                    changed = true;
                    break;
                }
            }
        }
        if let Some(rx) = &self.syntax {
            match rx.try_recv() {
                Ok(highlights) => {
                    self.file = Rc::new(BlameFile {
                        highlights: Some(highlights),
                    });
                    self.syntax = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.syntax = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        changed
    }

    fn prepare_syntax(&mut self) {
        if self
            .batches
            .iter()
            .flat_map(|batch| &batch.lines)
            .map(|line| line.content.len())
            .sum::<usize>()
            > 1024 * 1024
            || self
                .batches
                .iter()
                .flat_map(|batch| &batch.lines)
                .any(|line| line.content.len() > 16 * 1024)
        {
            return;
        }
        let batches = self.batches.clone();
        let path = self.request.path.clone();
        let config = self.config.clone();
        let cancel = self.cancel.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.syntax = Some(rx);
        if self
            .service
            .spawn(move || {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let source = batches
                    .iter()
                    .flat_map(|batch| &batch.lines)
                    .map(|line| line.content.as_str())
                    .collect::<String>();
                let spans =
                    highlight::highlight_blame_file(&config, &path.to_string_lossy(), source);
                if !cancel.load(Ordering::Relaxed) && spans.estimated_bytes() <= 32 * 1024 * 1024 {
                    let _ = tx.send(spans);
                }
            })
            .is_err()
        {
            self.syntax = None;
        }
    }

    pub fn take_target(&mut self) -> Option<u32> {
        let target = self.target?;
        if !self.loading
            || self
                .batches
                .iter()
                .flat_map(|batch| &batch.lines)
                .any(|line| line.line == target)
        {
            self.target.take()
        } else {
            None
        }
    }

    pub fn items(&self) -> Vec<Item> {
        let raw_path = self.request.path.to_string_lossy().into_owned();
        let path = crate::utils::display::display_path(&self.request.path);
        let revision = self
            .request
            .revision
            .as_deref()
            .unwrap_or("HEAD / worktree");
        let id = hash(("blame-page", &self.request.path, &self.request.revision));
        let mut items = vec![Item {
            id,
            unselectable: true,
            data: ItemData::Header(SectionHeader::Blame(path.clone(), revision.into())),
            ..Item::default()
        }];
        for (index, line) in self
            .batches
            .iter()
            .flat_map(|batch| &batch.lines)
            .enumerate()
        {
            let commit = &line.commit;
            items.push(Item {
                id: hash((id, "code", &commit.oid, line.line)),
                data: ItemData::BlameCodeLine {
                    attribution: commit.clone(),
                    blame_file: self.file.clone(),
                    line_i: index,
                    line_num: line.line,
                    orig_line_num: line.original_line,
                    content: line.content.clone(),
                    commit_hash: commit.oid.clone(),
                    file_path: raw_path.clone(),
                },
                ..Item::default()
            });
        }
        if self.loading || self.error.is_some() {
            items.push(Item {
                id: hash((id, "state")),
                unselectable: true,
                data: self.error.as_ref().map_or_else(
                    || ItemData::Raw("Loading blame…".into()),
                    |e| ItemData::Error(e.clone()),
                ),
                ..Item::default()
            });
        }
        items
    }
}

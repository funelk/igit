//! Pinned incremental history queries. No batch navigation or terminal access.
use super::refs::Reference;

pub(crate) struct StashEntry {
    pub oid: git2::Oid,
    pub index: usize,
    pub message: String,
}
#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub commit: super::commit::CommitSummary,
    pub parents: Vec<String>,
    pub associated_references: Vec<Reference>,
}
impl std::ops::Deref for HistoryEntry {
    type Target = super::commit::CommitSummary;
    fn deref(&self) -> &Self::Target {
        &self.commit
    }
}
impl std::ops::DerefMut for HistoryEntry {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.commit
    }
}
use super::{ReadScope, query::QueryError};
use crate::repository::git::tree;
use git2::{Oid, Repository};
use regex::Regex;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
};
#[derive(Clone, Debug)]
pub enum HistoryScope {
    Head,
    Selected(String),
    Explicit(Vec<Oid>),
    Local,
    Branches,
    Refs,
}
impl HistoryScope {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Head => "HEAD".into(),
            Self::Selected(name) => name.clone(),
            Self::Explicit(_) => "Selected commits".into(),
            Self::Local => "Local branches".into(),
            Self::Branches => "All branches".into(),
            Self::Refs => "All refs".into(),
        }
    }

    fn roots(&self, repo: &Repository, cancel: &AtomicBool) -> Result<Vec<Oid>, QueryError> {
        match self {
            Self::Head => Ok(repo
                .head()
                .and_then(|r| r.peel_to_commit())
                .map(|c| vec![c.id()])
                .unwrap_or_default()),
            Self::Selected(name) => Ok(vec![repo.revparse_single(name)?.peel_to_commit()?.id()]),
            Self::Explicit(roots) => Ok(roots.clone()),
            _ => {
                let mut roots = std::collections::HashSet::new();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                for (scanned, reference) in repo.references()?.enumerate() {
                    if scanned >= 20_000 || std::time::Instant::now() >= deadline {
                        return Err(QueryError::LimitExceeded(
                            "Graph truncated: root snapshot budget reached; refresh with a narrower scope".into(),
                        ));
                    }
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let reference = reference?;
                    let include = match self {
                        Self::Local => reference.is_branch(),
                        Self::Branches => reference.is_branch() || reference.is_remote(),
                        _ => {
                            crate::repository::refs::Reference::from_reference(&reference).is_some()
                        }
                    };
                    if include && let Ok(commit) = reference.peel_to_commit() {
                        roots.insert(commit.id());
                        if roots.len() > 4_096 {
                            return Err(QueryError::LimitExceeded(
                                "Graph root limit reached; select a single branch or HEAD".into(),
                            ));
                        }
                    }
                }
                let mut roots: Vec<_> = roots.into_iter().collect();
                roots.sort_unstable();
                Ok(roots)
            }
        }
    }
}

#[derive(Clone)]
pub struct HistoryService {
    path: Arc<PathBuf>,
    scope: ReadScope,
}
impl HistoryService {
    pub(crate) fn is_closed(&self) -> bool {
        self.scope.is_closed()
    }

    pub(crate) fn new(path: Arc<PathBuf>, scope: ReadScope) -> Self {
        Self { path, scope }
    }

    #[cfg(test)]
    pub(crate) fn token(&self) -> Arc<AtomicBool> {
        self.scope.token()
    }

    pub(crate) fn query_projected(
        &self,
        scope: HistoryScope,
        filter: Option<Regex>,
        initial: usize,
        project: impl FnMut(&mut tree::HistoryBatch) + Send + 'static,
    ) -> Result<super::query::QueryHandle<tree::HistoryBatch, usize>, QueryError> {
        let service = self.clone();
        let handle = super::query::QueryHandle::spawn(&self.scope, move |out, requests| {
            service.stream(scope, filter, out.cancel.clone(), requests, out, project);
            Ok(())
        })?;
        handle.request(initial.clamp(1, 4096))?;
        Ok(handle)
    }

    pub(crate) fn stream(
        &self,
        scope: HistoryScope,
        filter: Option<Regex>,
        cancel: Arc<AtomicBool>,
        rx: Receiver<usize>,
        tx: impl super::query::BatchSink<tree::HistoryBatch>,
        mut project: impl FnMut(&mut tree::HistoryBatch),
    ) {
        let path = &*self.path;

        let result = (|| -> Result<(), QueryError> {
            let repo = Repository::open(path).map_err(|e| e.to_string())?;
            let roots = scope.roots(&repo, &cancel)?;
            let budget = tree::WalkBudget::new(cancel.clone());
            let guard = budget.clone();
            let mut callback = move |id| guard.hide(id);
            let mut session =
                tree::HistorySession::new(&repo, &roots, filter, &cancel, &mut callback, budget)?;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let limit = match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                    Ok(limit) => limit,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => return Ok(()),
                };
                let mut batch = session.next_batch(limit, &cancel)?;
                project(&mut batch);
                let more = batch.more;
                if tx.publish(Ok(batch), &cancel).is_err() {
                    return Ok(());
                }
                if !more {
                    return Ok(());
                }
            }
        })();
        if !cancel.load(Ordering::Relaxed)
            && let Err(error) = result
        {
            let _ = tx.publish(Err(error), &cancel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AtomicBool, HistoryScope, Repository};
    #[test]
    fn root_budget_counts_unique_commits_not_branch_aliases() {
        let dir = temp_dir::TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let tree_id = repo.index().unwrap().write_tree().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        let signature = git2::Signature::now("Test", "test@example.invalid").unwrap();
        let oid = repo
            .commit(Some("HEAD"), &signature, &signature, "one root", &tree, &[])
            .unwrap();
        let mut packed = String::from("# pack-refs with: peeled fully-peeled sorted\n");
        for i in 0..5_000 {
            packed.push_str(&format!("{oid} refs/heads/alias-{i:05}\n"));
        }
        std::fs::write(repo.path().join("packed-refs"), packed).unwrap();
        let roots = HistoryScope::Branches
            .roots(&repo, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(roots, vec![oid]);
    }
}

#[derive(Debug)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub more: bool,
    pub notice: Option<String>,
}
#[derive(Clone, Debug)]
pub struct HistoryRequest {
    pub scope: HistoryScope,
    pub filter: Option<String>,
    pub initial_limit: usize,
}
pub struct HistoryQuery {
    inner: super::query::QueryHandle<HistoryPage, usize>,
}
impl HistoryQuery {
    pub fn request_more(&self, count: usize) -> Result<(), super::query::QueryError> {
        if !(1..=4096).contains(&count) {
            return Err(super::query::QueryError::InvalidRequest(
                "History batch size must be 1..=4096".into(),
            ));
        }
        self.inner.request(count)
    }

    pub fn try_next(
        &mut self,
    ) -> Result<Option<super::query::QueryEvent<HistoryPage>>, super::query::QueryError> {
        self.inner.try_next()
    }

    pub fn next(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<Option<super::query::QueryEvent<HistoryPage>>, super::query::QueryError> {
        self.inner.next(timeout)
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }
}
impl HistoryService {
    pub fn query(&self, request: HistoryRequest) -> Result<HistoryQuery, super::query::QueryError> {
        use super::query::{BatchSink, MapSink, QueryError, QueryHandle};
        if !(1..=4096).contains(&request.initial_limit) {
            return Err(QueryError::InvalidRequest(
                "History batch size must be 1..=4096".into(),
            ));
        }
        let filter = request
            .filter
            .map(|s| Regex::new(&s))
            .transpose()
            .map_err(|e| QueryError::InvalidRequest(e.to_string()))?;
        let initial = request.initial_limit;
        let service = self.clone();
        let handle = QueryHandle::spawn(&self.scope, move |out, requests| {
            let cancel = out.cancel.clone();
            let sink = MapSink(
                move |batch: Result<tree::HistoryBatch, QueryError>, cancel: &AtomicBool| {
                    out.publish(
                        batch.map(|batch| HistoryPage {
                            entries: batch
                                .rows
                                .into_iter()
                                .filter_map(|row| row.commit)
                                .collect(),
                            more: batch.more,
                            notice: batch.notice,
                        }),
                        cancel,
                    )
                },
            );
            service.stream(request.scope, filter, cancel, requests, sink, |_| {});
            Ok(())
        })?;
        handle.request(initial)?;
        Ok(HistoryQuery { inner: handle })
    }
}

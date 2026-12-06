//! Bounded repository references with worker-owned paging iterators.
/// Represent a reference in git, as found in `.git/refs/heads`, `.git/refs/tags`, etc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    Tag(String),
    Head(String),
    Remote(String),
    /// Anything else (e.g. a stash).
    Other(String),
}

impl Reference {
    /// Classify a reference, or `None` for ones we don't display (remote
    /// `HEAD` symrefs and prefetch refs).
    pub fn from_reference(reference: &git2::Reference) -> Option<Self> {
        if reference
            .name_bytes()
            .starts_with(b"refs/prefetch/remotes/")
        {
            return None;
        }
        let name = reference.shorthand().ok()?.to_string();
        if name.ends_with("/HEAD") || name.starts_with("prefetch/remotes/") {
            return None;
        }

        Some(if reference.is_remote() {
            Reference::Remote(name)
        } else if reference.is_tag() {
            Reference::Tag(name)
        } else if reference.is_branch() {
            Reference::Head(name)
        } else {
            Reference::Other(name)
        })
    }

    /// Convert to fully qualified refname (e.g., "refs/heads/main", "refs/tags/v1.0.0")
    pub fn to_full_refname(&self) -> String {
        match self {
            Reference::Head(name) => format!("refs/heads/{}", name),
            Reference::Tag(name) => format!("refs/tags/{}", name),
            Reference::Remote(name) => format!("refs/remotes/{}", name),
            Reference::Other(name) => format!("refs/{}", name),
        }
    }

    /// Get the shorthand name without refs/ prefix
    pub fn shorthand(&self) -> &str {
        match self {
            Reference::Head(name)
            | Reference::Tag(name)
            | Reference::Remote(name)
            | Reference::Other(name) => name,
        }
    }
}

use super::{ReadScope, query::QueryError};
use crate::repository::refs::Reference as Ref;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
};
pub(crate) const PAGE: usize = 200;
pub(crate) const MAX_ROWS: usize = 2_000;
pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const NAMES: [&str; 3] = ["Branches", "Remotes", "Tags"];
pub(crate) const GLOBS: [&str; 3] = ["refs/heads/*", "refs/remotes/*", "refs/tags/*"];
#[derive(Clone, Copy, Debug)]
pub enum HeadRelation {
    Current,
    Detached,
    Other,
}

#[derive(Debug)]
pub struct Row {
    pub name: String,
    pub kind: Ref,
    pub head_relation: HeadRelation,
}
#[derive(Debug)]
pub struct RefsBatch {
    pub group: usize,
    pub rows: Vec<Row>,
    pub more: bool,
}

#[derive(Clone)]
pub struct RefsService {
    path: Arc<PathBuf>,
    scope: ReadScope,
}
impl RefsService {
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

    pub(crate) fn stream(
        &self,
        initial_limits: [usize; 3],
        token: Arc<AtomicBool>,
        rx: Receiver<usize>,
        tx: impl super::query::BatchSink<RefsBatch>,
    ) {
        let path = &*self.path;

        let result = (|| -> Result<(), QueryError> {
            let repo = git2::Repository::open(path).map_err(|e| e.to_string())?;
            let head = repo.head().ok();
            let head_name = head.as_ref().and_then(|h| h.name().ok());
            let head_target = head.as_ref().and_then(|h| h.target());
            let detached = repo.head_detached().unwrap_or(false);
            // Iterators stay on this worker; only explicitly requested metadata
            // pages cross to the UI. One lookahead reference per group.
            let mut iterators = GLOBS.map(|glob| repo.references_glob(glob));
            let mut lookahead = std::array::from_fn::<_, 3, _>(|_| None);
            let mut counts = [0usize; 3];
            let mut first = [true; 3];
            let mut exhausted = initial_limits.map(|limit| limit == 0);
            let mut bytes = 0usize;
            let mut scanned = 0usize;
            loop {
                if token.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let group = match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                    Ok(group) => group,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => return Ok(()),
                };
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                let iterator = iterators[group].as_mut().map_err(|e| e.to_string())?;
                let limit = if first[group] {
                    initial_limits[group]
                } else {
                    PAGE
                };
                first[group] = false;
                let mut rows = Vec::with_capacity(limit);
                let mut more = false;
                loop {
                    if token.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    if scanned >= 100_000 || std::time::Instant::now() >= deadline {
                        return Err(QueryError::LimitExceeded("Refs truncated: scan/time budget reached; use external Git for remaining refs".into()));
                    }
                    let reference = match lookahead[group].take().or_else(|| iterator.next()) {
                        Some(reference) => reference.map_err(|e| e.to_string())?,
                        None => break,
                    };
                    scanned += 1;
                    let Some(kind) = Ref::from_reference(&reference) else {
                        continue;
                    };
                    let Ok(name) = reference.name() else {
                        continue;
                    };
                    if rows.len() == limit {
                        lookahead[group] = Some(Ok(reference));
                        more = true;
                        break;
                    }
                    if counts[group] >= MAX_ROWS
                        || bytes.saturating_add(name.len() * 2 + 128) > MAX_BYTES
                    {
                        // Publish the completed page before the explicit terminal notice.
                        if !rows.is_empty() {
                            let _ = tx.publish(
                                Ok(RefsBatch {
                                    group,
                                    rows,
                                    more: false,
                                }),
                                &token,
                            );
                        }
                        return Err(QueryError::LimitExceeded("Refs truncated: metadata budget reached (2,000 per group / 4 MiB); use external Git for remaining refs".into()));
                    }
                    let head_relation = if reference.name().ok() == head_name {
                        HeadRelation::Current
                    } else if detached && reference.target() == head_target {
                        HeadRelation::Detached
                    } else {
                        HeadRelation::Other
                    };
                    bytes += name.len() * 2 + 128;
                    counts[group] += 1;
                    rows.push(Row {
                        name: name.to_owned(),
                        kind,
                        head_relation,
                    });
                }
                exhausted[group] = !more;
                if tx
                    .publish(Ok(RefsBatch { group, rows, more }), &token)
                    .is_err()
                {
                    return Ok(());
                }
                if exhausted.into_iter().all(|done| done) {
                    return Ok(());
                }
            }
        })();
        if !token.load(Ordering::Relaxed)
            && let Err(error) = result
        {
            let _ = tx.publish(Err(error), &token);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum RefGroup {
    Branches,
    Remotes,
    Tags,
}
pub struct RefsQuery {
    inner: super::query::QueryHandle<RefsBatch, usize>,
}
impl RefsQuery {
    pub fn request_more(&self, group: RefGroup) -> Result<(), super::query::QueryError> {
        self.inner.request(group as usize)
    }

    pub fn try_next(
        &mut self,
    ) -> Result<Option<super::query::QueryEvent<RefsBatch>>, super::query::QueryError> {
        self.inner.try_next()
    }

    pub fn next(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<Option<super::query::QueryEvent<RefsBatch>>, super::query::QueryError> {
        self.inner.next(timeout)
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }
}
impl RefsService {
    pub fn query(&self) -> Result<RefsQuery, super::query::QueryError> {
        self.query_window([PAGE; 3])
    }

    pub(crate) fn query_window(
        &self,
        limits: [usize; 3],
    ) -> Result<RefsQuery, super::query::QueryError> {
        self.query_groups(
            limits,
            &[RefGroup::Branches, RefGroup::Remotes, RefGroup::Tags],
        )
    }

    pub(crate) fn query_picker(&self, branches_only: bool) -> Result<RefsQuery, QueryError> {
        let groups: &[_] = if branches_only {
            &[RefGroup::Branches]
        } else {
            &[RefGroup::Branches, RefGroup::Remotes, RefGroup::Tags]
        };
        self.query_groups(
            if branches_only {
                [PAGE, 0, 0]
            } else {
                [PAGE; 3]
            },
            groups,
        )
    }

    fn query_groups(
        &self,
        limits: [usize; 3],
        groups: &[RefGroup],
    ) -> Result<RefsQuery, QueryError> {
        let service = self.clone();
        let handle = super::query::QueryHandle::spawn(&self.scope, move |out, requests| {
            service.stream(limits, out.cancel.clone(), requests, out);
            Ok(())
        })?;
        for group in groups {
            handle.request(*group as usize)?;
        }
        Ok(RefsQuery { inner: handle })
    }
}

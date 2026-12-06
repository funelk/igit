use crate::utils::identity::hash;
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct FileKey {
    pub path: PathBuf,
    pub scope: FileScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FileScope {
    Unstaged,
    Staged,
    Untracked,
}

impl FileKey {
    pub(crate) fn is_staged(&self) -> bool {
        self.scope == FileScope::Staged
    }

    pub(crate) fn is_untracked(&self) -> bool {
        self.scope == FileScope::Untracked
    }

    pub(crate) fn id(&self) -> u64 {
        hash(("status-file", self))
    }
}

#[derive(Clone, Debug)]
pub struct StatusEntry {
    pub path: PathBuf,
    pub xy: [u8; 2],
}

#[derive(Clone, Debug, Default)]
pub struct StatusSnapshot {
    pub branch: String,
    pub entries: Vec<StatusEntry>,
    pub untracked: Vec<PathBuf>,
}

pub(crate) use super::commit::CommitSummary;
pub(crate) struct StashSummary {
    pub reference: String,
    pub message: String,
}

pub(crate) struct StatusMetadata {
    pub(crate) operation: Option<super::operations::RepositoryOperation>,
    pub(crate) commits: Vec<CommitSummary>,
    pub(crate) stashes: Vec<StashSummary>,
}

#[derive(Clone, Copy)]
pub(crate) struct MetadataOptions {
    pub commit_limit: usize,
    pub stash_limit: usize,
    pub include_commits: bool,
    pub include_stashes: bool,
}

use super::{ReadScope, git::status_query as status_data};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};
#[derive(Clone)]
pub struct StatusService {
    dir: Arc<PathBuf>,
    scope: ReadScope,
}
impl StatusService {
    pub(crate) fn is_closed(&self) -> bool {
        self.scope.is_closed()
    }

    pub(crate) fn new(dir: Arc<PathBuf>, scope: ReadScope) -> Self {
        Self { dir, scope }
    }

    /// Presentation preparation shares the service's query lifecycle and executor.
    pub(crate) fn query_prepared<T: Send + 'static>(
        &self,
        job: impl FnOnce(super::query::QueryEmitter<T>) + Send + 'static,
    ) -> Result<super::query::QueryHandle<T>, super::query::QueryError> {
        super::query::QueryHandle::once(&self.scope, move |out| {
            job(out);
            Ok(())
        })
    }

    pub(crate) fn token(&self) -> Arc<AtomicBool> {
        self.scope.token()
    }

    /// Blocking query for workers/headless clients. UI callers use a page worker.
    pub fn snapshot(&self, untracked: bool) -> Result<StatusSnapshot, String> {
        self.snapshot_with_cancel(untracked, &self.token())
    }

    pub(crate) fn snapshot_with_cancel(
        &self,
        untracked: bool,
        cancel: &AtomicBool,
    ) -> Result<StatusSnapshot, String> {
        if self.scope.is_closed() {
            return Err("Repository context is closed".into());
        }
        status_data::status(&self.dir, untracked, cancel)
    }

    pub(crate) fn metadata(&self, options: &MetadataOptions) -> Result<StatusMetadata, String> {
        if self.scope.is_closed() {
            return Err("Repository context is closed".into());
        }
        status_data::extras(&self.dir, options)
    }

    pub(crate) fn directory(
        &self,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<Vec<PathBuf>, String> {
        if self.scope.is_closed() {
            return Err("Repository context is closed".into());
        }
        let mut cmd = status_data::git(&self.dir);
        cmd.args([
            "status",
            "--porcelain=v2",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--",
        ])
        .arg(path);
        let bytes = super::git::process::run(cmd, cancel, status_data::STATUS_LIMIT)?;
        Ok(status_data::parse_status(&bytes)?.untracked)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BranchStatus {
    pub local: Option<String>,
    pub remote: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

/// Exact paths captured from the visible Changes group, separated by mutation kind.
#[derive(Clone, Debug, Default)]
pub(crate) struct ChangePaths {
    pub tracked: Vec<PathBuf>,
    pub untracked: Vec<PathBuf>,
}
impl ChangePaths {
    pub(crate) fn all(&self) -> Vec<PathBuf> {
        self.tracked
            .iter()
            .chain(&self.untracked)
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.tracked.len() + self.untracked.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tracked.is_empty() && self.untracked.is_empty()
    }
}

impl StatusService {
    pub fn query(
        &self,
        include_untracked: bool,
    ) -> Result<super::query::QueryHandle<StatusSnapshot>, super::query::QueryError> {
        let service = self.clone();
        super::query::QueryHandle::once(&self.scope, move |out| {
            let snapshot = service
                .snapshot_with_cancel(include_untracked, &out.cancel)
                .map_err(super::query::QueryError::Failed)?;
            out.batch(snapshot)
        })
    }
}

/// Git status represents unknown directories with a trailing slash. This is a
/// lexical status hint, not a filesystem metadata query.
pub(crate) fn is_directory_hint(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().ends_with(b"/")
}

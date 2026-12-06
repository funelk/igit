//! Repository-session ownership. Services contain no terminal or page state.
pub mod blame;
pub(crate) mod commit;
pub(crate) mod detail;
pub(crate) mod diff;
pub mod executor;
pub(crate) mod git;
pub mod history;
pub(crate) mod network;
pub(crate) mod operations;
pub mod query;
pub(crate) mod revision;
pub use status::{StatusEntry, StatusSnapshot};
pub mod refs;
pub use history::HistoryService;
pub use refs::RefsService;
pub mod status;
pub mod summary;
pub use detail::{HistoricalFile, HistoricalManifest, HistoricalScope};
pub use diff::{
    DiffRequest, DiffResult, DiffService, DiffSnapshot, FilePreviewResult, HistoricalDiff,
};
pub use status::StatusService;
mod scope;
mod stash;
use crate::{Result, error::Error};
use git2::Repository;
pub use operations::{
    FetchTarget, OperationError, OperationHandle, OperationOutput, OperationRequest,
    OperationService,
};
pub(crate) use scope::ReadScope;
use std::{path::Path, rc::Rc, sync::Arc};

/// One opened worktree session. Clones refer to the same services/lifecycle.
#[derive(Clone)]
pub struct RepositoryContext {
    inner: Rc<Context>,
}
/// Read-only session activity. Observing it does not keep the session open.
/// No query admission, write execution or shutdown capability is exposed.
#[derive(Clone)]
pub(crate) struct RepositoryActivity {
    scope: ReadScope,
    operations: Arc<OperationService>,
}
impl RepositoryActivity {
    pub(crate) fn is_closed(&self) -> bool {
        self.scope.is_closed()
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.operations.is_running()
    }
}
struct Context {
    repository: Rc<Repository>,
    scope: ReadScope,
    operations: Arc<OperationService>,
    status: StatusService,
    diff: DiffService,
    blame: blame::BlameService,
    refs: RefsService,
    history: HistoryService,
    summary: summary::SummaryService,
}
impl RepositoryContext {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::try_from(Rc::new(Repository::open(path).map_err(Error::OpenRepo)?))
    }

    /// Explicit composition seam. A shared executor may enforce a host-wide budget.
    pub fn with_executor(
        repository: Rc<Repository>,
        executor: Arc<dyn executor::QueryExecutor>,
    ) -> Result<Self> {
        repository.workdir().ok_or(Error::NoRepoWorkdir)?;
        let scope = ReadScope::with_executor(executor);
        let operations = Arc::new(OperationService::new(
            scope.clone(),
            repository.workdir().unwrap().to_path_buf(),
            repository.path().to_path_buf(),
        ));
        let dir = Arc::new(repository.workdir().unwrap().to_path_buf());
        let status = StatusService::new(dir.clone(), scope.clone());
        let blame = blame::BlameService::new(dir.clone(), scope.clone());
        let diff = DiffService::new(dir, scope.clone());
        let path = Arc::new(repository.path().to_path_buf());
        let refs = RefsService::new(path.clone(), scope.clone());
        let summary = summary::SummaryService::new(path.clone(), scope.clone());
        let history = HistoryService::new(path, scope.clone());
        Ok(Self {
            inner: Rc::new(Context {
                repository,
                scope,
                operations,
                status,
                diff,
                blame,
                refs,
                history,
                summary,
            }),
        })
    }

    pub(crate) fn repository(&self) -> &Rc<Repository> {
        &self.inner.repository
    }

    pub(crate) fn bind_command(&self, command: &mut std::process::Command) {
        git::environment::bind(command, self.workdir(), self.inner.repository.path());
    }

    pub fn workdir(&self) -> &Path {
        self.inner.repository.workdir().expect("checked on open")
    }

    pub fn summary(&self) -> &summary::SummaryService {
        &self.inner.summary
    }

    pub fn refs(&self) -> &RefsService {
        &self.inner.refs
    }

    pub fn history(&self) -> &HistoryService {
        &self.inner.history
    }

    pub fn status(&self) -> &StatusService {
        &self.inner.status
    }

    pub fn blame(&self) -> &blame::BlameService {
        &self.inner.blame
    }

    pub fn diff(&self) -> &DiffService {
        &self.inner.diff
    }

    pub fn operations(&self) -> &Arc<OperationService> {
        &self.inner.operations
    }

    pub(crate) fn activity(&self) -> RepositoryActivity {
        RepositoryActivity {
            scope: self.inner.scope.clone(),
            operations: self.inner.operations.clone(),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.inner.scope.is_closed()
    }

    /// Reject close while a captured write is outstanding. Callers first drain
    /// its result; accepted shutdown cancels reads without joining on the UI.
    pub fn shutdown(&self) -> Result<()> {
        if self.operations().is_running() {
            return Err(Error::CmdAlreadyRunning);
        }
        self.inner.scope.close().map_err(Error::MutationRejected)
    }
}
impl Drop for Context {
    fn drop(&mut self) {
        self.scope.close_on_drop();
    }
}

pub use commit::CommitSummary;

pub use git::mutation::CommandStep as OperationStep;

impl TryFrom<Rc<Repository>> for RepositoryContext {
    type Error = Error;
    fn try_from(repository: Rc<Repository>) -> Result<Self> {
        Self::with_executor(repository, Arc::new(executor::ThreadExecutor::default()))
    }
}

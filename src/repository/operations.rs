//! Context-wide write admission; each caller exclusively owns its result.
mod edit;
use super::ReadScope;
pub use crate::repository::git::mutation::CommandOutput as OperationOutput;
use crate::repository::git::mutation::WriteGuard;
pub(crate) use edit::{EditRequest, PatchOperation, PatchSelection};
use std::{
    fmt,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};
#[derive(Clone, Copy)]
pub(crate) enum PathOperation {
    Stage,
    Unstage,
    RestoreWorktree,
    RestoreIndexAndWorktree,
}
/// Internal captured command plan. UI targets and terminal types never cross this boundary.
pub(crate) struct OperationPlan {
    pub commands: Vec<(Command, Vec<u8>)>,
    guard: Option<WriteGuard>,
}
impl OperationPlan {
    pub(crate) fn paths(
        operation: PathOperation,
        paths: &[std::path::PathBuf],
    ) -> Result<Self, String> {
        let (verb, options): (&str, &[&str]) = match operation {
            PathOperation::Stage => ("add", &[]),
            PathOperation::Unstage => ("restore", &["--staged"]),
            PathOperation::RestoreWorktree => ("restore", &["--worktree"]),
            PathOperation::RestoreIndexAndWorktree => {
                ("restore", &["--worktree", "--source=HEAD", "--staged"])
            }
        };
        let command = super::git::pathspec::command(verb, options, paths)
            .map_err(|error| error.to_string())?;
        Ok(Self::commands(vec![command]))
    }

    pub(crate) fn discard_changes(paths: &super::status::ChangePaths) -> Result<Self, String> {
        // Preflight the complete clean scope before planning any tracked restore.
        let clean = if paths.untracked.is_empty() {
            None
        } else {
            Some(Self::clean_paths(&paths.untracked)?)
        };
        let mut commands = Vec::new();
        if !paths.tracked.is_empty() {
            commands.extend(Self::paths(PathOperation::RestoreWorktree, &paths.tracked)?.commands);
        }
        if let Some(clean) = clean {
            commands.extend(clean.commands);
        }
        Ok(Self::commands(commands))
    }

    pub(crate) fn commands(commands: Vec<(Command, Vec<u8>)>) -> Self {
        Self {
            commands,
            guard: None,
        }
    }

    pub(crate) fn with_guard(mut self, guard: Option<WriteGuard>) -> Self {
        self.guard = guard;
        self
    }
}
#[derive(Clone, Debug)]
pub enum OperationRequest {
    StashWorktree {
        message: String,
        include_untracked: bool,
        include_ignored: bool,
    },
    StagePaths(Vec<std::path::PathBuf>),
    UnstagePaths(Vec<std::path::PathBuf>),
    PushBranch {
        branch: Option<String>,
        remote: Option<String>,
    },
    FetchBranch {
        target: FetchTarget,
        remote: Option<String>,
    },
}
#[derive(Clone, Debug)]
pub enum FetchTarget {
    Current,
    LocalBranch(String),
    RemoteBranch(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OperationError {
    Busy,
    Closed,
    Rejected(String),
    WorkerStopped,
    AlreadyConsumed,
}
impl fmt::Display for OperationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("Git operation already running"),
            Self::Closed => f.write_str("Repository context is closed"),
            Self::Rejected(message) => f.write_str(message),
            Self::WorkerStopped => f.write_str("Command worker stopped"),
            Self::AlreadyConsumed => f.write_str("Operation result was already consumed"),
        }
    }
}
impl std::error::Error for OperationError {}
#[derive(Debug)]
struct Completion {
    active: Arc<AtomicBool>,
    finished: AtomicBool,
    released: AtomicBool,
}
impl Completion {
    fn finish(&self) {
        if !self.finished.swap(true, Ordering::SeqCst) && self.released.load(Ordering::SeqCst) {
            self.active.store(false, Ordering::SeqCst);
        }
    }

    fn release(&self) {
        if !self.released.swap(true, Ordering::SeqCst) && self.finished.load(Ordering::SeqCst) {
            self.active.store(false, Ordering::SeqCst);
        }
    }
}
struct WorkerCompletion(Arc<Completion>);
impl Drop for WorkerCompletion {
    fn drop(&mut self) {
        self.0.finish();
    }
}
/// Dropping the handle abandons delivery, not the issued write. Admission stays
/// closed until the worker finishes. No other Application can consume its result.
#[derive(Debug)]
#[must_use = "the operation handle owns completion delivery"]
pub struct OperationHandle {
    receiver: Receiver<Result<OperationOutput, String>>,
    cached: Option<Result<OperationOutput, String>>,
    completion: Arc<Completion>,
    consumed: bool,
}
impl Drop for OperationHandle {
    fn drop(&mut self) {
        self.completion.release();
    }
}
impl OperationHandle {
    pub fn try_result(&mut self) -> Result<Option<OperationOutput>, OperationError> {
        if self.consumed {
            return Ok(None);
        }
        let result = if let Some(result) = self.cached.take() {
            result
        } else {
            match self.receiver.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => {
                    self.consumed = true;
                    self.completion.release();
                    return Err(OperationError::WorkerStopped);
                }
            }
        };
        self.consumed = true;
        self.completion.release();
        result.map(Some).map_err(OperationError::Rejected)
    }

    pub(crate) fn wait_ready(&mut self) {
        if !self.consumed && self.cached.is_none() {
            self.cached = Some(
                self.receiver
                    .recv()
                    .unwrap_or_else(|_| Err("Command worker stopped".into())),
            );
        }
    }

    /// Blocking adapter for worker/headless clients; UI uses `try_result`.
    pub fn wait(mut self) -> Result<OperationOutput, OperationError> {
        if self.consumed {
            return Err(OperationError::AlreadyConsumed);
        }
        self.wait_ready();
        self.try_result()?.ok_or(OperationError::AlreadyConsumed)
    }
}
pub struct OperationService {
    scope: ReadScope,
    workdir: std::path::PathBuf,
    git_dir: std::path::PathBuf,
    active: Arc<AtomicBool>,
}
impl OperationService {
    pub(crate) fn new(
        scope: ReadScope,
        workdir: std::path::PathBuf,
        git_dir: std::path::PathBuf,
    ) -> Self {
        Self {
            scope,
            workdir,
            git_dir,
            active: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.active.load(Ordering::SeqCst) || self.scope.has_write()
    }

    pub(crate) fn begin_interactive(&self) -> Result<super::scope::WritePermit, String> {
        if self.active.load(Ordering::SeqCst) {
            return Err("Git operation already running".into());
        }
        self.scope.begin_write()
    }

    /// Typed, UI-independent public operations. No arbitrary Command/WriteGuard
    /// is exposed as a stable library contract.
    pub fn submit(&self, request: OperationRequest) -> Result<OperationHandle, OperationError> {
        if self.scope.is_closed() {
            return Err(OperationError::Closed);
        }
        if self.is_running() {
            return Err(OperationError::Busy);
        }
        let (command, input) = match request {
            OperationRequest::StashWorktree {
                message,
                include_untracked,
                include_ignored,
            } => {
                let dir = self.workdir.clone();
                let git_dir = self.git_dir.clone();
                return self.spawn(move || {
                    super::stash::worktree(
                        &dir,
                        &git_dir,
                        &message,
                        include_untracked,
                        include_ignored,
                    )
                });
            }
            OperationRequest::StagePaths(paths) => {
                let plan = self
                    .plan_paths(PathOperation::Stage, &paths)
                    .map_err(OperationError::Rejected)?;
                return self.capture(plan.commands, plan.guard);
            }
            OperationRequest::UnstagePaths(paths) => {
                let plan = self
                    .plan_paths(PathOperation::Unstage, &paths)
                    .map_err(OperationError::Rejected)?;
                return self.capture(plan.commands, plan.guard);
            }
            OperationRequest::PushBranch { branch, remote } => {
                let target = branch.map_or(
                    super::network::TransferTarget::Current,
                    super::network::TransferTarget::Local,
                );
                (self.transfer(target, remote, true)?, Vec::new())
            }
            OperationRequest::FetchBranch { target, remote } => {
                let target = match target {
                    FetchTarget::Current => super::network::TransferTarget::Current,
                    FetchTarget::LocalBranch(name) => super::network::TransferTarget::Local(name),
                    FetchTarget::RemoteBranch(name) => super::network::TransferTarget::Remote(name),
                };
                (self.transfer(target, remote, false)?, Vec::new())
            }
        };
        self.capture(vec![(command, input)], None)
    }

    fn transfer(
        &self,
        target: super::network::TransferTarget,
        remote: Option<String>,
        push: bool,
    ) -> Result<Command, OperationError> {
        let repo = git2::Repository::open(&self.git_dir)
            .map_err(|e| OperationError::Rejected(e.to_string()))?;
        let transfer = target.resolve(&repo).map_err(OperationError::Rejected)?;
        let remote = match remote {
            Some(remote) => remote,
            None => transfer
                .remote(&repo, push)
                .map_err(OperationError::Rejected)?
                .ok_or_else(|| {
                    OperationError::Rejected("No unambiguous remote; specify one explicitly".into())
                })?,
        };
        transfer
            .command(&repo, &remote, push)
            .map_err(OperationError::Rejected)
    }

    pub(crate) fn execute(&self, plan: OperationPlan) -> Result<OperationHandle, String> {
        self.capture(plan.commands, plan.guard)
            .map_err(|error| error.to_string())
    }

    fn capture(
        &self,
        mut commands: Vec<(Command, Vec<u8>)>,
        guard: Option<WriteGuard>,
    ) -> Result<OperationHandle, OperationError> {
        if commands.is_empty() {
            return Err(OperationError::Rejected("Empty Git operation".into()));
        }
        for (command, _) in &mut commands {
            super::git::environment::bind(command, &self.workdir, &self.git_dir);
        }
        self.spawn(move || {
            crate::repository::git::mutation::execute_batch(commands, guard, 1024 * 1024)
        })
    }

    fn spawn(
        &self,
        job: impl FnOnce() -> Result<OperationOutput, String> + Send + 'static,
    ) -> Result<OperationHandle, OperationError> {
        self.active
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| OperationError::Busy)?;
        let permit = match self.scope.begin_write() {
            Ok(permit) => permit,
            Err(_) => {
                self.active.store(false, Ordering::SeqCst);
                return Err(if self.scope.is_closed() {
                    OperationError::Closed
                } else {
                    OperationError::Busy
                });
            }
        };
        let completion = Arc::new(Completion {
            active: self.active.clone(),
            finished: AtomicBool::new(false),
            released: AtomicBool::new(false),
        });
        let worker = WorkerCompletion(completion.clone());
        let (tx, receiver) = mpsc::sync_channel(1);
        let handle = OperationHandle {
            receiver,
            cached: None,
            completion,
            consumed: false,
        };
        std::thread::Builder::new()
            .name("igit-write".into())
            .spawn(move || {
                let _worker = worker;
                let result = job();
                drop(permit);
                _worker.0.finish();
                let _ = tx.send(result);
            })
            .map_err(|e| OperationError::Rejected(e.to_string()))?;
        Ok(handle)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MergeStatus {
    pub head: String,
}

#[derive(Debug, Clone)]
pub(crate) struct RebaseStatus {
    pub onto: String,
    pub head_name: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RepositoryOperation {
    Rebase,
    RebaseApply,
    Merge,
    CherryPick,
    Revert,
}

#[cfg(test)]
mod handle_tests {
    use super::{Arc, AtomicBool, Command, Completion, OperationService, Ordering, ReadScope};
    #[test]
    fn late_completion_or_drop_cannot_release_the_next_operation() {
        for release_first in [false, true] {
            let active = Arc::new(AtomicBool::new(true));
            let completion = Completion {
                active: active.clone(),
                finished: AtomicBool::new(false),
                released: AtomicBool::new(false),
            };
            if release_first {
                completion.release();
                completion.finish();
            } else {
                completion.finish();
                completion.release();
            }
            assert!(!active.load(Ordering::SeqCst));
            active.store(true, Ordering::SeqCst);
            completion.finish();
            completion.release();
            assert!(active.load(Ordering::SeqCst));
        }
    }

    #[cfg(unix)]
    #[test]
    fn abandoned_handle_keeps_admission_closed_until_its_worker_finishes() {
        let dir = temp_dir::TempDir::new().unwrap();
        let scope = ReadScope::new();
        let service =
            OperationService::new(scope.clone(), dir.path().into(), dir.path().join(".git"));
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 0.1"]);
        let handle = service
            .execute(crate::repository::operations::OperationPlan::commands(
                vec![(command, Vec::new())],
            ))
            .unwrap();
        drop(handle);
        assert!(service.is_running());
        assert!(scope.close().is_err());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while service.is_running() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        scope.close().unwrap();
    }
}

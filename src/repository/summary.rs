//! Small, independently cancellable repository identity reads. No worktree scan.
use super::{
    ReadScope,
    query::{QueryError, QueryHandle},
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositorySummary {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub upstream_head: Option<String>,
    pub ahead_behind: Option<(usize, usize)>,
}
impl RepositorySummary {
    pub fn label(&self) -> String {
        self.branch.clone().unwrap_or_else(|| {
            self.head.as_ref().map_or("Unborn HEAD".into(), |id| {
                format!("HEAD@{}", &id[..id.len().min(8)])
            })
        })
    }
}
#[derive(Clone)]
pub struct SummaryService {
    path: Arc<PathBuf>,
    scope: ReadScope,
}
impl SummaryService {
    pub(crate) fn new(path: Arc<PathBuf>, scope: ReadScope) -> Self {
        Self { path, scope }
    }

    /// Publish identity first, then optional divergence. Matching OIDs reuse counts.
    pub fn query(
        &self,
        previous: Option<RepositorySummary>,
    ) -> Result<QueryHandle<RepositorySummary>, QueryError> {
        let path = self.path.clone();
        QueryHandle::spawn(&self.scope, move |out, _| {
            let repo = git2::Repository::open(path.as_ref())?;
            let mut value = RepositorySummary::default();
            match repo.head() {
                Ok(head) => {
                    value.head = head.target().map(|id| id.to_string());
                    if head.is_branch() {
                        value.branch = head.shorthand().ok().map(str::to_owned);
                    }
                }
                Err(e)
                    if matches!(
                        e.code(),
                        git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound
                    ) =>
                {
                    value.branch = repo.find_reference("HEAD").ok().and_then(|head| {
                        head.symbolic_target()
                            .ok()
                            .flatten()
                            .and_then(|s| s.strip_prefix("refs/heads/"))
                            .map(str::to_owned)
                    });
                }
                Err(e) => return Err(e.into()),
            }
            if let Some(name) = &value.branch
                && let Ok(branch) = repo.find_branch(name, git2::BranchType::Local)
                && let Ok(upstream) = branch.upstream()
            {
                value.upstream = upstream.name()?.map(str::to_owned);
                value.upstream_head = upstream.get().target().map(|id| id.to_string());
            }
            // A configured but unfetched/deleted tracking ref is not "no upstream".
            if value.upstream.is_none()
                && let Some(name) = &value.branch
            {
                let config = repo.config()?;
                if let (Ok(remote), Ok(merge)) = (
                    config.get_string(&format!("branch.{name}.remote")),
                    config.get_string(&format!("branch.{name}.merge")),
                ) {
                    let branch = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
                    value.upstream = Some(if remote == "." {
                        branch.to_string()
                    } else {
                        format!("{remote}/{branch}")
                    });
                }
            }
            if let Some(previous) = previous
                && previous.head == value.head
                && previous.upstream_head == value.upstream_head
            {
                value.ahead_behind = previous.ahead_behind;
            }
            out.batch(value.clone())?;
            if value.ahead_behind.is_none()
                && let (Some(head), Some(upstream)) = (&value.head, &value.upstream_head)
            {
                let mut command = super::git::environment::command(&repo);
                command.args([
                    "--no-optional-locks",
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{head}...{upstream}"),
                ]);
                let bytes = super::git::process::run(command, &out.cancel, 1024)
                    .map_err(QueryError::Failed)?;
                let mut numbers = std::str::from_utf8(&bytes)
                    .map_err(|e| QueryError::Failed(e.to_string()))?
                    .split_whitespace();
                let ahead = numbers.next().and_then(|s| s.parse().ok());
                let behind = numbers.next().and_then(|s| s.parse().ok());
                if let (Some(ahead), Some(behind)) = (ahead, behind) {
                    value.ahead_behind = Some((ahead, behind));
                    out.batch(value)?;
                }
            }
            Ok(())
        })
    }
}

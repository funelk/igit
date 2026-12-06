//! Immutable blame records with interned commit metadata, published in batches.
use super::git::parse::blame::Parser;
use super::{
    ReadScope,
    query::{QueryError, QueryHandle},
};
use std::{path::PathBuf, sync::Arc};
#[derive(Clone, Debug)]
pub struct BlameCommit {
    pub oid: String,
    pub author: String,
    pub authored_at: i64,
    pub summary: String,
}
#[derive(Clone, Debug)]
pub struct BlameLine {
    pub commit: Arc<BlameCommit>,
    pub line: u32,
    pub original_line: u32,
    pub content: String,
}
#[derive(Debug)]
pub struct BlameBatch {
    pub lines: Vec<BlameLine>,
}
#[derive(Clone, Debug)]
pub struct BlameRequest {
    pub path: PathBuf,
    pub revision: Option<String>,
}
#[derive(Clone)]
pub struct BlameService {
    dir: Arc<PathBuf>,
    scope: ReadScope,
}
impl BlameService {
    pub(crate) fn is_closed(&self) -> bool {
        self.scope.is_closed()
    }

    pub(crate) fn new(dir: Arc<PathBuf>, scope: ReadScope) -> Self {
        Self { dir, scope }
    }

    pub(crate) fn spawn(
        &self,
        job: impl FnOnce() + Send + 'static,
    ) -> Result<(), super::query::QueryError> {
        self.scope.spawn(job)
    }

    pub(crate) fn token(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.scope.token()
    }

    pub fn query(&self, request: BlameRequest) -> Result<QueryHandle<BlameBatch>, QueryError> {
        if request.path.as_os_str().is_empty()
            || request
                .path
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(QueryError::InvalidRequest(
                "Blame requires a repository-relative file path".into(),
            ));
        }
        let dir = self.dir.clone();
        QueryHandle::once(&self.scope, move |out| {
            let mut command = super::git::status_query::git(&dir);
            command.args(["blame", "--line-porcelain"]);
            if let Some(revision) = &request.revision {
                // Resolve explicitly first: revision text cannot inject Git options.
                let repo =
                    git2::Repository::open(&*dir).map_err(|e| QueryError::Failed(e.to_string()))?;
                let commit = repo
                    .revparse_single(revision)
                    .and_then(|o| o.peel_to_commit())
                    .map_err(|e| QueryError::Failed(e.to_string()))?;
                command.arg(commit.id().to_string());
            }
            command.arg("--").arg(&request.path);
            let token = out.cancel.clone();
            let mut parser = Parser::default();
            let mut batch = Vec::new();
            super::git::process::stream_lines(
                command,
                token,
                32 * 1024 * 1024,
                move |bytes, stop| {
                    if bytes.is_empty() {
                        parser.finish()?;
                        if !batch.is_empty() {
                            out.batch_until(
                                BlameBatch {
                                    lines: std::mem::take(&mut batch),
                                },
                                stop,
                            )?;
                        }
                        return Ok(());
                    }
                    if bytes.contains(&0) {
                        return Err(QueryError::Failed(
                            "Binary blame source; use external Git".into(),
                        ));
                    }
                    if let Some(line) = parser.line(bytes)? {
                        batch.push(line);
                        if batch.len() == 128 {
                            out.batch_until(
                                BlameBatch {
                                    lines: std::mem::take(&mut batch),
                                },
                                stop,
                            )?;
                        }
                    }
                    Ok(())
                },
            )?;
            Ok(())
        })
    }
}

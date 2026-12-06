mod source;
use super::{ReadScope, status::FileKey};
pub(crate) use source::{ChangeBlock, DiffType, PatchMode, SourceDiff};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
#[derive(Clone)]
pub struct DiffService {
    pub(super) dir: Arc<PathBuf>,
    pub(super) scope: ReadScope,
}
impl DiffService {
    pub(crate) fn is_closed(&self) -> bool {
        self.scope.is_closed()
    }

    pub(crate) fn new(dir: Arc<PathBuf>, scope: ReadScope) -> Self {
        Self { dir, scope }
    }

    pub(crate) fn token(&self) -> Arc<AtomicBool> {
        self.scope.token()
    }

    pub(crate) fn load(
        &self,
        key: &FileKey,
        full: bool,
        cancel: &AtomicBool,
    ) -> Result<SourceDiff, String> {
        if self.scope.is_closed() {
            return Err("Repository context is closed".into());
        }
        super::git::diff_query::diff(&self.dir, key, full, cancel)
    }
}

pub(crate) mod preview;

pub mod patch;

#[derive(Clone, Debug)]
pub struct DiffRequest {
    pub path: PathBuf,
    pub scope: super::status::FileScope,
    pub full_context: bool,
}
#[derive(Debug)]
pub struct DiffResult {
    pub patch: String,
    pub request: DiffRequest,
}
/// Compatibility name for a patch result, not a pre-write version token.
pub type DiffSnapshot = DiffResult;
impl DiffService {
    pub fn query(
        &self,
        request: DiffRequest,
    ) -> Result<super::query::QueryHandle<DiffSnapshot>, super::query::QueryError> {
        use super::query::{QueryError, QueryHandle};
        if request.path.as_os_str().is_empty()
            || request
                .path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
            || request.scope == super::status::FileScope::Untracked
        {
            return Err(QueryError::InvalidRequest("Diff query requires a tracked repository-relative file; use file preview for untracked content".into()));
        }
        let service = self.clone();
        QueryHandle::once(&self.scope, move |out| {
            let diff = service
                .load(
                    &FileKey {
                        path: request.path.clone(),
                        scope: request.scope,
                    },
                    request.full_context,
                    &out.cancel,
                )
                .map_err(QueryError::Failed)?;
            out.batch(DiffSnapshot {
                patch: diff.text,
                request,
            })
        })
    }
}

#[derive(Debug)]
pub struct HistoricalDiff {
    pub patch: String,
}
#[derive(Debug)]
pub struct FilePreviewResult {
    pub path: PathBuf,
    pub text: String,
}
impl DiffService {
    /// Preview untracked content without exposing UI spans or internal write guards.
    pub fn preview(
        &self,
        path: PathBuf,
    ) -> Result<super::query::QueryHandle<FilePreviewResult>, super::query::QueryError> {
        let service = self.clone();
        super::query::QueryHandle::once(&self.scope, move |out| {
            if path.as_os_str().is_empty() {
                return Err(super::query::QueryError::InvalidRequest(
                    "Preview requires a path".into(),
                ));
            }
            let preview = service
                .untracked_preview(&path, &out.cancel)
                .map_err(super::query::QueryError::Failed)?;
            out.batch(FilePreviewResult {
                path: preview.path,
                text: preview.text,
            })
        })
    }
}

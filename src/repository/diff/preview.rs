use super::DiffService;
use std::{path::PathBuf, sync::Arc};
#[derive(Debug)]
pub(crate) struct FilePreview {
    pub path: PathBuf,
    pub text: String,
    pub snapshot: Arc<PreviewSnapshot>,
}

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
impl DiffService {
    pub(crate) fn untracked_preview(
        &self,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<FilePreview, String> {
        if self.token().load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err("Preview requires a repository-relative path".into());
        }
        let before = PreviewSnapshot::capture(&self.dir, path, 2 * 1024 * 1024)?;
        let text = before.preview_text()?;
        if text.lines().count() > 20_000 {
            return Err("Preview exceeds 20,000 lines; Add file remains available".into());
        }
        let after = PreviewSnapshot::capture(&self.dir, path, 2 * 1024 * 1024)?;
        if before != after {
            return Err("File changed while loading preview; refresh".into());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        Ok(FilePreview {
            path: path.into(),
            text,
            snapshot: Arc::new(before),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::repository) enum FileContent {
    Missing,
    File { bytes: Arc<[u8]>, executable: bool },
    Symlink(PathBuf),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreviewSnapshot {
    pub(in crate::repository) dir: PathBuf,
    pub(in crate::repository) path: PathBuf,
    pub(in crate::repository) head: Option<git2::Oid>,
    pub(in crate::repository) index: Vec<(u8, git2::Oid, u32)>,
    pub(in crate::repository) content: FileContent,
}

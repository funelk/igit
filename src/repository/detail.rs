//! Immutable commit/stash manifests and demand-driven historical file reads.
use super::DiffService;
use crate::repository::diff::{DiffType, SourceDiff};
use crate::{repository::git, utils::identity::hash};
use git2::Repository;
use std::{
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};
const PATCH_LIMIT: usize = 2 * 1024 * 1024;
const MANIFEST_LIMIT: usize = 4 * 1024 * 1024;
const FILE_LIMIT: usize = 20_000;
const SUMMARY_LIMIT: usize = 64 * 1024;
const LINE_LIMIT: usize = 20_000;
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Section {
    Commit,
    Staged,
    Unstaged,
    Untracked,
}
#[derive(Clone)]
pub(crate) struct Spec {
    pub(crate) section: Section,
    pub(crate) from: Option<String>,
    pub(crate) to: String,
}
#[derive(Clone)]
pub(crate) struct Entry {
    pub(crate) id: u64,
    pub(crate) path: PathBuf,
    pub(crate) spec: Spec,
}
pub(crate) enum Event<P> {
    Manifest(crate::repository::commit::CommitDetails, Vec<Entry>),
    Patch(u64, Result<P, String>),
    Failed(String),
}

impl DiffService {
    fn detail_manifest(
        &self,
        reference: &str,
        stash: bool,
        cancel: &AtomicBool,
    ) -> Result<
        (
            Repository,
            crate::repository::commit::CommitDetails,
            Vec<Entry>,
        ),
        String,
    > {
        let repo = Repository::open(&*self.dir).map_err(|e| e.to_string())?;
        let mut summary = git::show_summary(&repo, reference).map_err(|e| e.to_string())?;
        if summary.details.len() > SUMMARY_LIMIT {
            let mut end = SUMMARY_LIMIT;
            while !summary.details.is_char_boundary(end) {
                end -= 1;
            }
            summary.details.truncate(end);
            summary
                .details
                .push_str("\n[Commit message preview truncated]");
            summary.details.shrink_to_fit();
        }
        let oid = summary.hash.clone();
        let commit = repo
            .find_commit(oid.parse().map_err(|e: git2::Error| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut specs = Vec::new();
        if stash && commit.parent_count() >= 2 {
            specs.push(Spec {
                section: Section::Staged,
                from: Some(format!("{oid}^1")),
                to: format!("{oid}^2"),
            });
            specs.push(Spec {
                section: Section::Unstaged,
                from: Some(format!("{oid}^2")),
                to: oid.clone(),
            });
            if commit.parent_count() >= 3 {
                specs.push(Spec {
                    section: Section::Untracked,
                    from: None,
                    to: format!("{oid}^3"),
                });
            }
        } else {
            specs.push(Spec {
                section: if stash {
                    Section::Unstaged
                } else {
                    Section::Commit
                },
                from: (commit.parent_count() > 0).then(|| format!("{oid}^1")),
                to: oid,
            });
        }
        drop(commit);
        let mut entries = Vec::new();
        for spec in specs {
            let mut cmd = command(&repo, &spec);
            cmd.args([
                "--name-only",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
            ]);
            let bytes = crate::repository::git::process::run(cmd, cancel, MANIFEST_LIMIT)?;
            for raw in bytes.split(|b| *b == 0).filter(|b| !b.is_empty()) {
                if entries.len() >= FILE_LIMIT {
                    return Err("Detail file limit exceeded; use an external diff".into());
                }
                let path = raw_path(raw)?;
                entries.push(Entry {
                    id: hash(("history-file", &summary.hash, spec.section as u8, &path)),
                    path,
                    spec: spec.clone(),
                });
            }
        }
        Ok((repo, summary, entries))
    }

    pub(crate) fn query_detail<P: Send + 'static>(
        &self,
        reference: String,
        stash: bool,
        full: bool,
        prepare: impl Fn(SourceDiff, &AtomicBool) -> Result<P, String> + Send + 'static,
    ) -> Result<super::query::QueryHandle<Event<P>, Vec<u64>>, super::query::QueryError> {
        let service = self.clone();
        super::query::QueryHandle::spawn(&self.scope, move |out, work| {
            service.stream_detail(reference, stash, full, out, work, prepare);
            Ok(())
        })
    }

    fn stream_detail<P>(
        &self,
        reference: String,
        stash: bool,
        full: bool,
        tx: super::query::QueryEmitter<Event<P>>,
        work: Receiver<Vec<u64>>,
        prepare: impl Fn(SourceDiff, &AtomicBool) -> Result<P, String>,
    ) {
        let cancel = tx.cancel.clone();
        let manifest = self.detail_manifest(&reference, stash, &cancel);
        let (repo, summary, entries) = match manifest {
            Ok(result) => result,
            Err(error) => {
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.batch(Event::Failed(error));
                }
                return;
            }
        };
        if cancel.load(Ordering::Relaxed)
            || tx.batch(Event::Manifest(summary, entries.clone())).is_err()
        {
            return;
        }
        while !cancel.load(Ordering::Relaxed) {
            let ids = match work.recv_timeout(Duration::from_millis(50)) {
                Ok(ids) => ids,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return,
            };
            for id in ids {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let Some(entry) = entries.iter().find(|e| e.id == id) else {
                    continue;
                };
                let result = load_historical(&repo, entry, full, &cancel)
                    .and_then(|diff| prepare(diff, &cancel));
                if cancel.load(Ordering::Relaxed) || tx.batch(Event::Patch(id, result)).is_err() {
                    return;
                }
            }
        }
    }
}
fn load_historical(
    repo: &Repository,
    entry: &Entry,
    full: bool,
    cancel: &AtomicBool,
) -> Result<SourceDiff, String> {
    let diff = query(repo, entry, false, cancel)?;
    if full {
        let mut display = query(repo, entry, true, cancel)?;
        display.canonical = Some(Box::new(diff));
        Ok(display)
    } else {
        Ok(diff)
    }
}

fn command(repo: &Repository, spec: &Spec) -> Command {
    let mut cmd = Command::new("git");
    cmd.env("GIT_LITERAL_PATHSPECS", "1")
        .current_dir(repo.workdir().unwrap_or(repo.path()));
    super::git::environment::bind(&mut cmd, repo.workdir().unwrap_or(repo.path()), repo.path());
    if let Some(from) = &spec.from {
        cmd.args(["diff", from, &spec.to]);
    } else {
        cmd.args(["diff-tree", "-r", "--root", "--no-commit-id", &spec.to]);
    }
    cmd
}

fn query(
    repo: &Repository,
    entry: &Entry,
    full: bool,
    cancel: &AtomicBool,
) -> Result<SourceDiff, String> {
    let mut cmd = command(repo, &entry.spec);
    cmd.args([
        "-p",
        "--no-ext-diff",
        "--no-textconv",
        "--full-index",
        "--no-renames",
        "--no-color",
    ]);
    if full {
        cmd.arg("--unified=20000");
    }
    cmd.arg("--").arg(&entry.path);
    let bytes = crate::repository::git::process::run(cmd, cancel, PATCH_LIMIT)?;
    let text =
        String::from_utf8(bytes).map_err(|_| "Preview is not UTF-8; use an external diff")?;
    if text.lines().count() > LINE_LIMIT {
        return Err("Preview line limit exceeded; use an external diff".into());
    }
    let file_diffs = crate::repository::diff::patch::Parser::new(&text)
        .parse_diff()
        .map_err(|e| format!("Cannot parse preview: {e:?}"))?;
    Ok(SourceDiff {
        snapshot: None,
        text,
        file_diffs,
        diff_type: DiffType::TreeToTree,
        commit: Some(entry.spec.to.clone()),
        canonical: None,
    })
}

fn raw_path(bytes: &[u8]) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(std::ffi::OsString::from_vec(bytes.to_vec()).into())
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes.to_vec())
            .map(PathBuf::from)
            .map_err(|_| "Path is not UTF-8".into())
    }
}

/// Historical sections remain domain values, independent of terminal groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoricalScope {
    Commit,
    Staged,
    Unstaged,
    Untracked,
}
#[derive(Clone, Debug)]
pub struct HistoricalFile {
    pub path: PathBuf,
    pub scope: HistoricalScope,
    pub from: Option<String>,
    pub to: String,
}
#[derive(Debug)]
pub struct HistoricalManifest {
    pub oid: String,
    pub summary: String,
    pub metadata: String,
    pub files: Vec<HistoricalFile>,
}
impl DiffService {
    pub fn manifest(
        &self,
        reference: String,
        stash: bool,
    ) -> Result<super::query::QueryHandle<HistoricalManifest>, super::query::QueryError> {
        let service = self.clone();
        super::query::QueryHandle::once(&self.scope, move |out| {
            let (_, summary, entries) = service
                .detail_manifest(&reference, stash, &out.cancel)
                .map_err(super::query::QueryError::Failed)?;
            let files = entries
                .into_iter()
                .map(|entry| HistoricalFile {
                    path: entry.path,
                    scope: match entry.spec.section {
                        Section::Commit => HistoricalScope::Commit,
                        Section::Staged => HistoricalScope::Staged,
                        Section::Unstaged => HistoricalScope::Unstaged,
                        Section::Untracked => HistoricalScope::Untracked,
                    },
                    from: entry.spec.from,
                    to: entry.spec.to,
                })
                .collect();
            out.batch(HistoricalManifest {
                oid: summary.hash,
                summary: summary.summary,
                metadata: summary.details,
                files,
            })
        })
    }

    pub fn historical_diff(
        &self,
        file: HistoricalFile,
        full_context: bool,
    ) -> Result<super::query::QueryHandle<super::diff::HistoricalDiff>, super::query::QueryError>
    {
        let service = self.clone();
        super::query::QueryHandle::once(&self.scope, move |out| {
            if file.path.as_os_str().is_empty()
                || file
                    .path
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err(super::query::QueryError::InvalidRequest(
                    "Historical diff needs a repository-relative path".into(),
                ));
            }
            let repo = Repository::open(&*service.dir)?;
            // Pin caller-supplied revisions before adding Git arguments.
            let resolve = |name: &str| {
                repo.revparse_single(name)
                    .and_then(|object| object.peel_to_commit())
                    .map(|commit| commit.id().to_string())
            };
            let spec = Spec {
                section: match file.scope {
                    HistoricalScope::Commit => Section::Commit,
                    HistoricalScope::Staged => Section::Staged,
                    HistoricalScope::Unstaged => Section::Unstaged,
                    HistoricalScope::Untracked => Section::Untracked,
                },
                from: file.from.as_deref().map(resolve).transpose()?,
                to: resolve(&file.to)?,
            };
            let entry = Entry {
                id: 0,
                path: file.path,
                spec,
            };
            let diff = load_historical(&repo, &entry, full_context, &out.cancel)
                .map_err(super::query::QueryError::Failed)?;
            out.batch(super::diff::HistoricalDiff { patch: diff.text })
        })
    }
}

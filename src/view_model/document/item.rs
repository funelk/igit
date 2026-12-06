use std::{ops::Range, path::PathBuf, rc::Rc};

use crate::{view_model::document::diff::DiffPresentation, view_model::syntax::BlameHighlights};

/// Source coordinates prepared once during item construction, never by scanning
/// preceding text on each frame. Width is shared by every hunk of a file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DiffLineNumbers {
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub width: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum ItemData {
    Raw(String),
    ScopeLabel(String),
    GraphMore,
    RefsMore {
        group: usize,
    },
    PagedGroupTitle {
        name: &'static str,
        loaded: usize,
        more: bool,
        loading: bool,
    },
    GroupTitle {
        name: &'static str,
        count: Option<usize>,
    },
    ReviewDirectory {
        path: PathBuf,
    },
    DetailFile {
        id: u64,
        path: PathBuf,
    },
    LazyFile {
        key: crate::repository::status::FileKey,
        code: char,
    },
    Directory {
        path: PathBuf,
        staged: bool,
        paths: Rc<Vec<PathBuf>>,
    },
    UntrackedDirectory {
        path: PathBuf,
        paths: Rc<Vec<PathBuf>>,
    },
    AllChanges(Rc<crate::repository::status::ChangePaths>),
    ChangesDirectory {
        path: PathBuf,
        paths: Rc<crate::repository::status::ChangePaths>,
    },
    AllUnstaged(usize),
    AllStaged(usize),
    AllUntracked(Vec<PathBuf>),
    Reference {
        prefix: &'static str,
        kind: Ref,
    },
    Commit {
        /// `git log --graph` prefix, e.g. `"*   "`. Empty for logs without a
        /// graph (e.g. the status page's recent commits).
        graph: String,
        oid: String,
        short_id: String,
        associated_references: Vec<Ref>,
        summary: String,
        author: String,
        age: String,
    },
    Untracked(PathBuf),
    UntrackedLine {
        preview: Rc<crate::view_model::status::UntrackedPreview>,
        line_i: usize,
    },
    Delta {
        diff: Rc<DiffPresentation>,
        file_i: usize,
        commit: Option<String>,
    },
    ChangeBlock {
        diff: Rc<DiffPresentation>,
        file_i: usize,
        block: crate::repository::diff::ChangeBlock,
    },
    Hunk {
        diff: Rc<DiffPresentation>,
        file_i: usize,
        hunk_i: usize,
    },
    SplitLine(crate::view_model::page::split::Row),
    HunkLine {
        diff: Rc<DiffPresentation>,
        file_i: usize,
        hunk_i: usize,
        line_i: usize,
        line_range: Range<usize>,
        numbers: DiffLineNumbers,
    },
    Stash {
        message: String,
        stash_ref: String,
        id: usize,
    },
    Header(SectionHeader),
    BranchStatus(String, u32, u32),
    Error(String),
    BlameHeader {
        commit_hash: String,
        short_hash: String,
        _author: String,
        _author_time: i64,
        summary: String,
        file_path: String,
        line_num: u32,        // orig line in the introducing commit (for show-page nav)
        blamed_line_num: u32, // line number in the blamed file (for blame-view nav)
    },
    BlameCodeLine {
        attribution: std::sync::Arc<crate::repository::blame::BlameCommit>,
        blame_file: Rc<BlameFile>,
        line_i: usize,
        line_num: u32,
        orig_line_num: u32,
        content: String,
        commit_hash: String,
        file_path: String,
    },
}

#[derive(Debug)]
pub(crate) struct BlameFile {
    pub highlights: Option<BlameHighlights>,
}

impl ItemData {
    pub(crate) fn write_guard(
        &self,
        dir: &std::path::Path,
    ) -> Option<crate::repository::git::mutation::WriteGuard> {
        match self {
            Self::UntrackedLine { preview, .. } => {
                Some(crate::repository::git::mutation::WriteGuard::Snapshot(
                    preview.file.snapshot.clone(),
                ))
            }
            Self::Delta { diff, file_i, .. }
            | Self::Hunk { diff, file_i, .. }
            | Self::ChangeBlock { diff, file_i, .. }
            | Self::HunkLine { diff, file_i, .. } => {
                crate::repository::git::mutation::WriteGuard::for_diff(dir, diff, *file_i)
            }
            _ => None,
        }
    }

    /// Original comparison source for a resolved operation target.
    pub(crate) fn diff(&self) -> Option<&Rc<DiffPresentation>> {
        match self {
            Self::Delta { diff, .. }
            | Self::Hunk { diff, .. }
            | Self::ChangeBlock { diff, .. }
            | Self::HunkLine { diff, .. } => Some(diff),
            _ => None,
        }
    }

    pub(crate) fn is_section(&self) -> bool {
        matches!(
            self,
            ItemData::GraphMore
                | ItemData::RefsMore { .. }
                | ItemData::GroupTitle { .. }
                | ItemData::PagedGroupTitle { .. }
                | ItemData::LazyFile { .. }
                | ItemData::ReviewDirectory { .. }
                | ItemData::DetailFile { .. }
                | ItemData::Directory { .. }
                | ItemData::UntrackedDirectory { .. }
                | ItemData::AllChanges(_)
                | ItemData::ChangesDirectory { .. }
                | ItemData::AllUnstaged(_)
                | ItemData::AllStaged(_)
                | ItemData::AllUntracked(_)
                | ItemData::Untracked(_)
                | ItemData::Delta { .. }
                | ItemData::Hunk { .. }
                | ItemData::ChangeBlock { .. }
                | ItemData::Header(_)
                | ItemData::BranchStatus(_, _, _)
        )
    }

    pub(crate) fn rev(&self) -> Option<Revision> {
        match &self {
            ItemData::Reference { kind, .. } => Some(Revision::Ref(kind.clone())),
            ItemData::Commit {
                oid,
                associated_references,
                ..
            } => associated_references
                .first()
                .cloned()
                .map(Revision::Ref)
                .or_else(|| Some(Revision::Commit(oid.to_owned()))),
            ItemData::BlameHeader { commit_hash, .. }
            | ItemData::BlameCodeLine { commit_hash, .. } => {
                Some(Revision::Commit(commit_hash.clone()))
            }
            _ => None,
        }
    }
}

impl Default for ItemData {
    fn default() -> Self {
        ItemData::Raw(String::new())
    }
}

use crate::repository::{refs::Reference as Ref, revision::Revision};

#[derive(Clone, Debug)]
pub(crate) enum SectionHeader {
    Remote(String),
    Tags,
    Branches,
    NoBranch,
    OnBranch(String),
    Rebase(String, String),
    Merge(String),
    Revert(String),
    CherryPick(String),
    Stashes,
    RecentCommits,
    Commit(String),
    StashRef(String),
    StagedChanges(usize),
    UnstagedChanges(usize),
    UntrackedFiles(usize),
    Blame(String, String),
}

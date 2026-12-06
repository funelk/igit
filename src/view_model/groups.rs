//! Semantic Status groups. Ordinal shortcuts are presentation, not identity.
use crate::utils::identity::hash;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusGroup {
    Changes,
    Staged,
    Stashes,
    Graph,
    Unstaged,
    Untracked,
    RecentCommits,
}
impl StatusGroup {
    pub const MODERN: [Self; 4] = [Self::Changes, Self::Staged, Self::Stashes, Self::Graph];
    pub const LEGACY: [Self; 5] = [
        Self::Unstaged,
        Self::Staged,
        Self::Untracked,
        Self::Stashes,
        Self::RecentCommits,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Changes => "changes",
            Self::Staged => "staged_changes",
            Self::Stashes => "stashes",
            Self::Graph => "status_graph",
            Self::Unstaged => "unstaged_changes",
            Self::Untracked => "untracked",
            Self::RecentCommits => "recent_commits",
        }
    }

    pub fn id(self) -> u64 {
        hash(self.key())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Changes => "Changes",
            Self::Staged => "Staged",
            Self::Stashes => "Stashes",
            Self::Graph => "Graph",
            Self::Unstaged => "Unstaged",
            Self::Untracked => "Untracked",
            Self::RecentCommits => "Recent commits",
        }
    }
}

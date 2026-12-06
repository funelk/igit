//! Presentation-owned syntax cache around immutable repository diff data.
use crate::repository::diff::SourceDiff;
use crate::view_model::syntax::HunkHighlights;
use std::{collections::HashMap, ops::Deref, sync::Arc};

#[derive(Debug, Clone)]
pub(crate) struct DiffPresentation {
    source: SourceDiff,
    pub syntax: SyntaxPreparation,
}
/// Explicit rendering policy: background misses stay plain and never parse in a draw call.
#[derive(Debug, Clone)]
pub(crate) enum SyntaxPreparation {
    OnDemand,
    Background(HashMap<(usize, usize), Arc<HunkHighlights>>),
}
impl SyntaxPreparation {
    pub fn prepared(&self) -> Option<&HashMap<(usize, usize), Arc<HunkHighlights>>> {
        match self {
            Self::OnDemand => None,
            Self::Background(spans) => Some(spans),
        }
    }

    pub fn insert(&mut self, key: (usize, usize), spans: Arc<HunkHighlights>) {
        if let Self::Background(prepared) = self {
            prepared.insert(key, spans);
        }
    }
}
impl From<SourceDiff> for DiffPresentation {
    fn from(source: SourceDiff) -> Self {
        Self {
            source,
            syntax: SyntaxPreparation::OnDemand,
        }
    }
}
impl DiffPresentation {
    pub(crate) fn background(source: SourceDiff) -> Self {
        Self {
            source,
            syntax: SyntaxPreparation::Background(HashMap::new()),
        }
    }
}
impl Deref for DiffPresentation {
    type Target = SourceDiff;
    fn deref(&self) -> &Self::Target {
        &self.source
    }
}
impl DiffPresentation {
    pub(crate) fn reuse_snapshot(
        &mut self,
        snapshot: Option<Arc<crate::repository::diff::preview::PreviewSnapshot>>,
    ) {
        self.source.snapshot = snapshot.clone();
        if let Some(canonical) = &mut self.source.canonical {
            canonical.snapshot = snapshot;
        }
    }
}

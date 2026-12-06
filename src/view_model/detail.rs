use crate::repository::detail::{Entry, Event, Section};
use crate::view_model::document::diff::DiffPresentation;
use crate::{
    Result,
    config::Config,
    view_model::document::item::{ItemData, SectionHeader},
    view_model::document::{self as items, Item, hash},
    view_model::page::PageViewModel,
};
use std::{
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
const LINE_LIMIT: usize = 20_000;
const CACHE_FILES: usize = 32;
const CACHE_BYTES: usize = 32 * 1024 * 1024;

pub(crate) struct DetailViewModel {
    service: crate::repository::DiffService,
    reference: String,
    stash: bool,
    config: Arc<Config>,
    full: bool,
    tree_sections: std::collections::HashSet<Section>,
    summary: Option<crate::repository::commit::CommitDetails>,
    entries: Vec<Entry>,
    patches: Vec<(u64, Rc<DiffPresentation>)>,
    failures: HashMap<u64, String>,
    query: Option<crate::repository::query::QueryHandle<Event<DiffPresentation>, Vec<u64>>>,
    loading: bool,
    pending: Vec<u64>,
    error: Option<String>,
    retry: super::query_retry::QueryRetry,
    target: Option<(String, u32)>,
}

pub(crate) fn create(
    layout: std::rc::Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    diff_service: crate::repository::DiffService,
    size: (u16, u16),
    reference: String,
    stash: bool,
    target: Option<(String, u32)>,
) -> Result<PageViewModel> {
    if diff_service.is_closed() {
        return Err(crate::error::Error::MutationRejected(
            "Repository context is closed".into(),
        ));
    }
    let mut view = DetailViewModel {
        service: diff_service,
        reference,
        stash,
        config: config.clone(),
        full: false,
        tree_sections: Default::default(),
        summary: None,
        entries: Vec::new(),
        patches: Vec::new(),
        failures: HashMap::new(),
        query: None,
        loading: true,
        pending: Vec::new(),
        error: None,
        retry: Default::default(),
        target,
    };
    let initial = view.items();
    let mut page = PageViewModel::new(layout, config, size, Box::new(move || Ok(initial.clone())))?;
    view.refresh();
    page.content = crate::view_model::page::PageContent::Detail(Box::new(view));
    Ok(page)
}

impl DetailViewModel {
    pub(crate) fn commit_summary(&self) -> Option<&crate::repository::commit::CommitDetails> {
        if self.stash {
            None
        } else {
            self.summary.as_ref()
        }
    }

    pub(crate) fn suspend(&mut self) {
        self.retry.reset();
        self.query = None;
        self.loading = false;
    }

    pub fn refresh(&mut self) {
        self.retry.reset();
        self.query = None;
        self.loading = true;
        self.error = None;
        self.entries.clear();
        self.patches.clear();
        self.failures.clear();
        self.pending.clear();
        let config = self.config.clone();
        match self.service.query_detail(
            self.reference.clone(),
            self.stash,
            self.full,
            move |diff, cancel| prepare(diff, &config, cancel),
        ) {
            Ok(query) => self.query = Some(query),
            Err(error) if self.retry.defer(&error) => (),
            Err(error) => {
                self.loading = false;
                self.error = Some(error.to_string());
            }
        }
    }

    pub fn demand(&mut self, ids: &[u64]) {
        if self.loading || self.error.is_some() || !self.pending.is_empty() {
            return;
        }
        let mut wanted = ids
            .iter()
            .copied()
            .filter(|id| {
                self.entries.iter().any(|entry| entry.id == *id)
                    && !self.patches.iter().any(|(key, _)| key == id)
                    && !self.failures.contains_key(id)
            })
            .take(CACHE_FILES)
            .collect::<Vec<_>>();
        if let Some((path, _)) = &self.target
            && let Some(entry) = self.entries.iter().find(|e| e.path == Path::new(path))
            && !self.patches.iter().any(|(id, _)| *id == entry.id)
            && !self.failures.contains_key(&entry.id)
        {
            wanted.retain(|id| *id != entry.id);
            wanted.insert(0, entry.id);
            wanted.truncate(CACHE_FILES);
        }
        wanted.dedup();
        if !wanted.is_empty()
            && self
                .query
                .as_ref()
                .is_some_and(|query| query.request(wanted.clone()).is_ok())
        {
            self.pending = wanted;
        }
    }

    pub fn poll(&mut self) -> bool {
        if self.retry.ready() {
            self.refresh();
            return true;
        }
        let mut changed = false;
        for _ in 0..2 {
            use crate::repository::query::QueryEvent;
            let event = match self.query.as_mut().map(|query| query.try_next()) {
                Some(Ok(Some(QueryEvent::Batch(event)))) => event,
                Some(Err(error)) => Event::Failed(error.to_string()),
                Some(Ok(Some(QueryEvent::Finished))) => {
                    self.query = None;
                    break;
                }
                _ => break,
            };
            changed = true;
            match event {
                Event::Manifest(summary, entries) => {
                    self.reference = summary.hash.clone();
                    self.summary = Some(summary);
                    self.entries = entries;
                    self.loading = false;
                }
                Event::Patch(id, result) => {
                    self.pending.retain(|key| *key != id);
                    match result {
                        Ok(diff) => {
                            self.patches.push((id, Rc::new(diff)));
                            while self.patches.len() > CACHE_FILES
                                || self
                                    .patches
                                    .iter()
                                    .map(|(_, d)| diff_bytes(d))
                                    .sum::<usize>()
                                    > CACHE_BYTES
                                || self
                                    .patches
                                    .iter()
                                    .map(|(_, d)| d.text.lines().count())
                                    .sum::<usize>()
                                    > LINE_LIMIT
                            {
                                self.patches.remove(0);
                            }
                        }
                        Err(error) => {
                            self.failures.insert(id, error.chars().take(512).collect());
                        }
                    }
                }
                Event::Failed(error) => {
                    self.error = Some(error);
                    self.loading = false;
                    self.query = None;
                }
            }
        }
        changed
    }

    pub fn failed(&self, id: u64) -> bool {
        self.failures.contains_key(&id)
    }

    pub fn ready(&self) -> bool {
        !self.loading && self.pending.is_empty() && self.error.is_none()
    }

    fn section_id(&self, section: Section) -> u64 {
        let title = self.summary.as_ref().map_or(&self.reference, |c| &c.hash);
        let root = hash(("history-details", title));
        if section == Section::Commit {
            root
        } else {
            hash((root, section as u8))
        }
    }

    pub(crate) fn groups(&self) -> Vec<(u64, &'static str)> {
        if !self.stash {
            return vec![(self.section_id(Section::Commit), "Commit files")];
        }
        [
            (Section::Staged, "Staged"),
            (Section::Unstaged, "Unstaged"),
            (Section::Untracked, "Untracked"),
        ]
        .into_iter()
        .filter(|(s, _)| self.entries.iter().any(|e| e.spec.section == *s))
        .map(|(s, label)| (self.section_id(s), label))
        .collect()
    }

    pub(crate) fn tree_for(&self, group: u64) -> bool {
        [
            Section::Commit,
            Section::Staged,
            Section::Unstaged,
            Section::Untracked,
        ]
        .into_iter()
        .any(|s| self.section_id(s) == group && self.tree_sections.contains(&s))
    }

    pub(crate) fn set_tree(&mut self, group: u64, tree: bool) {
        for section in [
            Section::Commit,
            Section::Staged,
            Section::Unstaged,
            Section::Untracked,
        ] {
            if self.section_id(section) == group {
                if tree {
                    self.tree_sections.insert(section);
                } else {
                    self.tree_sections.remove(&section);
                }
            }
        }
    }

    pub fn full_diff(&self) -> bool {
        self.full
    }

    pub fn set_full_diff(&mut self, full: bool) {
        if self.full != full {
            self.full = full;
            self.refresh();
        }
    }

    pub fn take_target(&mut self) -> Option<(String, u32)> {
        let (file, _) = self.target.as_ref()?;
        if !self.loading
            && self
                .entries
                .iter()
                .filter(|e| e.path == Path::new(file))
                .all(|e| {
                    self.patches.iter().any(|(id, _)| *id == e.id)
                        || self.failures.contains_key(&e.id)
                })
        {
            self.target.take()
        } else {
            None
        }
    }

    pub fn status_label(&self) -> String {
        if self.error.is_some() {
            "Detail error · g r retry".into()
        } else if self.loading {
            "Loading details…".into()
        } else if !self.pending.is_empty() {
            "Loading preview…".into()
        } else {
            "Ready".into()
        }
    }

    pub fn items(&self) -> Vec<Item> {
        let title = self.summary.as_ref().map_or(&self.reference, |c| &c.hash);
        let id = hash(("history-details", title));
        let mut out = vec![Item {
            id,
            data: ItemData::Header(if self.stash {
                SectionHeader::StashRef(title.clone())
            } else {
                SectionHeader::Commit(title.clone())
            }),
            ..Item::default()
        }];
        if let Some(summary) = &self.summary {
            out.extend(summary.details.lines().enumerate().map(|(i, line)| Item {
                id: hash((id, "summary", i)),
                depth: 1,
                unselectable: true,
                data: ItemData::Raw(line.to_string()),
                ..Item::default()
            }));
        }
        for section in [
            Section::Commit,
            Section::Staged,
            Section::Unstaged,
            Section::Untracked,
        ] {
            let count = self
                .entries
                .iter()
                .filter(|e| e.spec.section == section)
                .count();
            if count == 0 {
                continue;
            }
            out.push(items::blank_line());
            let section_id = hash((id, section as u8));
            let depth = if section == Section::Commit {
                1
            } else {
                out.push(Item {
                    id: section_id,
                    data: ItemData::Header(match section {
                        Section::Staged => SectionHeader::StagedChanges(count),
                        Section::Unstaged => SectionHeader::UnstagedChanges(count),
                        _ => SectionHeader::UntrackedFiles(count),
                    }),
                    ..Item::default()
                });
                1
            };
            let tree = self.tree_sections.contains(&section);
            let mut entries: Vec<_> = self
                .entries
                .iter()
                .filter(|e| e.spec.section == section)
                .collect();
            if tree {
                entries.sort_by(|a, b| a.path.cmp(&b.path));
            }
            let mut directories = std::collections::HashSet::new();
            for entry in entries {
                let parents: Vec<_> = if tree {
                    entry
                        .path
                        .ancestors()
                        .skip(1)
                        .filter(|p| !p.as_os_str().is_empty())
                        .collect()
                } else {
                    Vec::new()
                };
                for (level, path) in parents.iter().rev().enumerate() {
                    if directories.insert(path.to_path_buf()) {
                        out.push(Item {
                            id: hash((section_id, "review-directory", path)),
                            depth: depth + level,
                            data: ItemData::ReviewDirectory {
                                path: path.to_path_buf(),
                            },
                            ..Item::default()
                        });
                    }
                }
                let depth = depth + parents.len();
                if let Some((_, diff)) = self.patches.iter().find(|(key, _)| *key == entry.id) {
                    let mut files = items::create_diff_items(
                        diff,
                        section_id,
                        depth,
                        true,
                        Some(title.clone()),
                        true,
                    )
                    .collect::<Vec<_>>();
                    if let Some(first) = files.first_mut() {
                        first.id = entry.id;
                    }
                    out.extend(files);
                } else {
                    out.push(Item {
                        id: entry.id,
                        depth,
                        default_collapsed: true,
                        data: ItemData::DetailFile {
                            id: entry.id,
                            path: entry.path.clone(),
                        },
                        ..Item::default()
                    });
                    out.push(Item {
                        id: hash((entry.id, "state")),
                        depth: depth + 1,
                        unselectable: true,
                        data: if let Some(error) = self.failures.get(&entry.id) {
                            ItemData::Error(error.clone())
                        } else {
                            ItemData::Raw("Expand to load preview…".into())
                        },
                        ..Item::default()
                    });
                }
            }
        }
        if self.loading || self.error.is_some() {
            out.push(Item {
                id: hash((id, "state")),
                depth: 1,
                unselectable: true,
                data: if let Some(error) = &self.error {
                    ItemData::Error(error.clone())
                } else {
                    ItemData::Raw("Loading details…".into())
                },
                ..Item::default()
            });
        }
        out
    }
}
fn diff_bytes(diff: &DiffPresentation) -> usize {
    diff.text.len()
        + diff.canonical.as_ref().map_or(0, |d| d.text.len())
        + diff
            .syntax
            .prepared()
            .map_or(0, |h| h.values().map(|h| h.estimated_bytes()).sum())
}

fn prepare(
    diff: crate::repository::diff::SourceDiff,
    config: &Config,
    cancel: &AtomicBool,
) -> Result<DiffPresentation, String> {
    let mut diff = DiffPresentation::background(diff);
    if diff.text.len() <= 1024 * 1024 && diff.text.lines().all(|l| l.len() <= 16 * 1024) {
        let source = Rc::new(diff.clone());
        for (file_i, file) in source.file_diffs.iter().enumerate() {
            for hunk_i in 0..file.hunks.len() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                if source.hunk_content(file_i, hunk_i).len() > 64 * 1024 {
                    continue;
                }
                let spans =
                    crate::view_model::syntax::compute_hunk(config, &source, file_i, hunk_i);
                diff.syntax.insert((file_i, hunk_i), spans);
            }
        }
    }
    if diff_bytes(&diff) > CACHE_BYTES {
        return Err("Preview memory limit exceeded; use an external diff".into());
    }
    Ok(diff)
}

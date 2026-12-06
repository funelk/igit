use crate::view_model::groups::StatusGroup;
#[cfg(test)]
use std::thread;
mod changes;
#[cfg(test)]
use crate::repository::git::process::run;
#[cfg(test)]
use crate::repository::git::status_query::parse_status;
use crate::repository::status::FileKey;
use crate::repository::status::{
    MetadataOptions, StatusEntry as Entry, StatusMetadata as Extras, StatusSnapshot as Snapshot,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    Result,
    config::Config,
    view_model::document::diff::DiffPresentation,
    view_model::document::item::ItemData,
    view_model::document::{self as items, Item},
    view_model::page::PageViewModel,
};

const CACHE_LIMIT: usize = 128 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct UntrackedPreview {
    pub file: crate::repository::diff::preview::FilePreview,
    pub lines: Vec<std::ops::Range<usize>>,
    pub highlights: Option<crate::view_model::syntax::BlameHighlights>,
}
impl UntrackedPreview {
    fn bytes(&self) -> usize {
        self.file.text.len()
            + self.file.snapshot.estimated_bytes()
            + self.lines.capacity() * std::mem::size_of::<std::ops::Range<usize>>()
            + self.highlights.as_ref().map_or(0, |h| h.estimated_bytes())
    }
}
enum Event {
    Tracked(Snapshot),
    Untracked(Vec<PathBuf>),
    Extras(Extras),
    DiffLoaded(FileKey, DiffPresentation),
    Directory(FileKey, Vec<PathBuf>),
    Preview(FileKey, UntrackedPreview),
    Failed(Option<FileKey>, String),
    Done,
}

struct Task {
    query: Option<crate::repository::query::QueryHandle<Event>>,
    error: Option<crate::repository::query::QueryError>,
}
impl Task {
    fn spawn(
        service: crate::repository::StatusService,
        f: impl FnOnce(Arc<AtomicBool>, crate::repository::query::QueryEmitter<Event>) + Send + 'static,
    ) -> Self {
        match service.query_prepared(move |out| f(out.cancel.clone(), out)) {
            Ok(query) => Self {
                query: Some(query),
                error: None,
            },
            Err(error) => Self {
                query: None,
                error: Some(error),
            },
        }
    }

    fn cancel(&self) {
        if let Some(query) = &self.query {
            query.cancel();
        }
    }

    fn poll(&mut self) -> Option<Event> {
        use crate::repository::query::{QueryError, QueryEvent};
        if let Some(error) = self.error.take() {
            return Some(Event::Failed(None, error.to_string()));
        }
        let Some(query) = &mut self.query else {
            return Some(Event::Done);
        };
        match query.try_next() {
            Ok(Some(QueryEvent::Batch(event))) => Some(event),
            Ok(None) => None,
            Ok(Some(QueryEvent::Finished)) | Err(QueryError::Cancelled) => Some(Event::Done),
            Err(error) => {
                self.query = None;
                Some(Event::Failed(None, error.to_string()))
            }
        }
    }
}

use crate::repository::status::is_directory_hint as is_directory;
use crate::utils::display::display_text;

pub(crate) struct StatusViewModel {
    structure_changed: bool,
    graph_changed: bool,
    changed_files: HashSet<FileKey>,
    service: crate::repository::StatusService,
    pub(crate) graph: crate::view_model::graph::GraphViewModel,
    graph_pending: bool,
    diff_service: crate::repository::DiffService,
    config: Arc<Config>,
    snapshot: Snapshot,
    extras: Option<Extras>,
    status_task: Option<Task>,
    diff_task: Option<(FileKey, Task)>,
    pending_refresh: bool,
    paused: bool,
    stale: bool,
    generation: u64,
    snapshot_versions: HashMap<u64, u64>,
    cache_generation: HashMap<FileKey, u64>,
    directory_generation: HashMap<PathBuf, u64>,
    untracked_ready: bool,
    tracked_ready: bool,
    error: Option<String>,
    wanted: Vec<FileKey>,
    cache: HashMap<FileKey, Result<Rc<DiffPresentation>, String>>,
    lru: VecDeque<FileKey>,
    directories: HashMap<PathBuf, Result<Vec<PathBuf>, String>>,
    directory_lru: VecDeque<PathBuf>,
    previews: HashMap<PathBuf, Result<Rc<UntrackedPreview>, String>>,
    preview_generation: HashMap<PathBuf, u64>,
    refreshed: Instant,
    tree_groups: HashSet<u64>,
    full_diff_groups: HashSet<u64>,
    refresh_scope: Option<u64>,
    active_scope: Option<u64>,
}

pub(crate) fn create(
    layout: std::rc::Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    status_service: crate::repository::StatusService,
    diff_service: crate::repository::DiffService,
    history_service: crate::repository::HistoryService,
    size: (u16, u16),
) -> Result<PageViewModel> {
    if status_service.is_closed() || diff_service.is_closed() || history_service.is_closed() {
        return Err(crate::error::Error::MutationRejected(
            "Repository context is closed".into(),
        ));
    }
    let mut view = StatusViewModel {
        structure_changed: true,
        graph_changed: false,
        changed_files: HashSet::new(),
        service: status_service,
        graph_pending: true,
        graph: crate::view_model::graph::GraphViewModel::new(
            history_service,
            crate::repository::history::HistoryScope::Head,
            config.general.recent_commits_limit,
            None,
        ),
        diff_service,
        config,
        snapshot: Snapshot::default(),
        extras: None,
        status_task: None,
        diff_task: None,
        pending_refresh: true,
        paused: false,
        stale: true,
        generation: 1,
        snapshot_versions: HashMap::new(),
        cache_generation: HashMap::new(),
        directory_generation: HashMap::new(),
        untracked_ready: false,
        tracked_ready: false,
        error: None,
        wanted: vec![],
        cache: HashMap::new(),
        lru: VecDeque::new(),
        directories: HashMap::new(),
        directory_lru: VecDeque::new(),
        previews: HashMap::new(),
        preview_generation: HashMap::new(),
        refreshed: Instant::now(),
        tree_groups: HashSet::new(),
        full_diff_groups: HashSet::new(),
        refresh_scope: None,
        active_scope: None,
    };
    let initial = view.items();
    let mut page = PageViewModel::new(
        layout,
        view.config.clone(),
        size,
        Box::new(move || Ok(initial.clone())),
    )?;
    view.start_status();
    page.content = crate::view_model::page::PageContent::Status(Box::new(view));
    page.focus_group(0);
    Ok(page)
}

impl StatusViewModel {
    pub fn suspend(&mut self) {
        self.graph.suspend();
        self.refresh();
        self.paused = true;
        self.status_task = None;
        self.diff_task = None;
    }

    pub fn resume(&mut self) {
        self.paused = false;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        self.request_refresh(None);
    }

    pub fn refresh_group(&mut self, group: u64) {
        if group == StatusGroup::Graph.id() {
            self.graph_pending = false;
            self.graph.refresh();
            return;
        }
        self.request_refresh(if self.tracked_ready {
            Some(group)
        } else {
            None
        });
    }

    fn request_refresh(&mut self, scope: Option<u64>) {
        if scope.is_none() {
            self.graph.suspend();
            self.graph_pending = true;
        }
        self.stale = true;
        self.pending_refresh = true;
        self.refresh_scope = scope;
        let old_generation = self.generation;
        self.generation = self.generation.wrapping_add(1);
        for (group, version) in &mut self.snapshot_versions {
            if scope.is_some_and(|scope| {
                scope != *group
                    && !(scope == StatusGroup::Changes.id()
                        && [StatusGroup::Unstaged.id(), StatusGroup::Untracked.id()]
                            .contains(group))
            }) && *version == old_generation
            {
                *version = self.generation;
            }
        }
        // Preserve freshness and prepared previews outside a scoped refresh.
        if let Some(group) = scope {
            for (key, version) in &mut self.cache_generation {
                let affected = (group == StatusGroup::Changes.id() && !key.is_staged())
                    || group
                        == items::hash(if key.is_staged() {
                            "staged_changes"
                        } else {
                            "unstaged_changes"
                        });
                if !affected && *version == old_generation {
                    *version = self.generation;
                }
            }
            if group != StatusGroup::Untracked.id() && group != StatusGroup::Changes.id() {
                for version in self
                    .directory_generation
                    .values_mut()
                    .chain(self.preview_generation.values_mut())
                {
                    if *version == old_generation {
                        *version = self.generation;
                    }
                }
            }
        }
        self.wanted.clear();
        if let Some(task) = &self.status_task {
            task.cancel();
        }
        if let Some((key, task)) = &self.diff_task
            && self.key_refreshing(key)
        {
            task.cancel();
        }
    }

    pub fn full_diff_for(&self, group: u64) -> bool {
        let group = if group == StatusGroup::Changes.id() {
            StatusGroup::Unstaged.id()
        } else {
            group
        };
        self.full_diff_groups.contains(&group)
    }

    pub fn set_full_diff(&mut self, group: u64, full: bool) {
        let group = if group == StatusGroup::Changes.id() {
            StatusGroup::Unstaged.id()
        } else {
            group
        };
        if ![StatusGroup::Staged.id(), StatusGroup::Unstaged.id()].contains(&group) {
            return;
        }
        let changed = if full {
            self.full_diff_groups.insert(group)
        } else {
            self.full_diff_groups.remove(&group)
        };
        if !changed {
            return;
        }
        let affected = |key: &FileKey| {
            !key.is_untracked()
                && group
                    == items::hash(if key.is_staged() {
                        "staged_changes"
                    } else {
                        "unstaged_changes"
                    })
        };
        if self
            .diff_task
            .as_ref()
            .is_some_and(|(key, _)| affected(key))
        {
            self.diff_task.take();
        }
        self.cache.retain(|key, _| !affected(key));
        self.cache_generation.retain(|key, _| !affected(key));
        self.lru.retain(|key| !affected(key));
    }

    pub fn tree_for(&self, group: u64) -> bool {
        let group = if group == StatusGroup::Changes.id() {
            StatusGroup::Unstaged.id()
        } else {
            group
        };
        self.tree_groups.contains(&group)
    }

    pub fn set_group_tree(&mut self, group: u64, tree: bool) {
        if group == StatusGroup::Changes.id() {
            self.set_group_tree(StatusGroup::Untracked.id(), tree);
            self.set_group_tree(StatusGroup::Unstaged.id(), tree);
            return;
        }
        if tree {
            self.tree_groups.insert(group);
        } else {
            self.tree_groups.remove(&group);
        }
    }

    pub fn group_supports_tree(group: u64) -> bool {
        ["changes", "unstaged_changes", "staged_changes", "untracked"]
            .into_iter()
            .any(|g| items::hash(g) == group)
    }

    fn group_current(&self, group: u64) -> bool {
        !self.paused && self.snapshot_versions.get(&group) == Some(&self.generation)
    }

    fn key_refreshing(&self, key: &FileKey) -> bool {
        !self.group_current(items::hash(if key.is_untracked() {
            "untracked"
        } else if key.is_staged() {
            "staged_changes"
        } else {
            "unstaged_changes"
        }))
    }

    fn start_status(&mut self) {
        if self.paused || !self.pending_refresh || self.status_task.is_some() {
            return;
        }
        self.pending_refresh = false;
        self.error = None;
        let service = self.service.clone();
        let scope = self.refresh_scope;
        self.active_scope = scope;
        let options = MetadataOptions {
            commit_limit: self.config.general.recent_commits_limit,
            stash_limit: self.config.general.stash_list_limit,
            include_commits: false,
            include_stashes: scope != Some(StatusGroup::RecentCommits.id()),
        };
        self.status_task = Some(Task::spawn(service.clone(), move |token, tx| {
            let result = (|| {
                if scope.is_none()
                    || scope.is_some_and(|g| {
                        ["changes", "unstaged_changes", "staged_changes"]
                            .into_iter()
                            .any(|name| items::hash(name) == g)
                    })
                {
                    tx.batch(Event::Tracked(service.snapshot_with_cancel(false, &token)?))
                        .map_err(|e| e.to_string())?;
                }
                if token.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if scope.is_none()
                    || scope.is_some_and(|g| {
                        ["stashes", "recent_commits"]
                            .into_iter()
                            .any(|name| items::hash(name) == g)
                    })
                {
                    tx.batch(Event::Extras(service.metadata(&options)?))
                        .map_err(|e| e.to_string())?;
                }
                if token.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if scope.is_none()
                    || scope == Some(StatusGroup::Untracked.id())
                    || scope == Some(StatusGroup::Changes.id())
                {
                    tx.batch(Event::Untracked(
                        service.snapshot_with_cancel(true, &token)?.untracked,
                    ))
                    .map_err(|e| e.to_string())?;
                }
                Ok::<_, String>(())
            })();
            if let Err(e) = result {
                let _ = tx.batch(Event::Failed(None, e));
            }
        }));
    }

    pub(crate) fn stale_directory_for(&self, path: &Path) -> Option<FileKey> {
        self.directories
            .keys()
            .find(|root| {
                self.directory_generation.get(*root) != Some(&self.generation)
                    && path.starts_with(root)
                    && self.snapshot.untracked.contains(root)
            })
            .map(|root| FileKey {
                path: root.clone(),
                scope: crate::repository::status::FileScope::Untracked,
            })
    }

    pub(crate) fn demand_graph(&mut self, visible: bool, selected: bool) -> bool {
        if !self.paused
            && self.graph_pending
            && (selected
                || (visible
                    && self.group_current(StatusGroup::Unstaged.id())
                    && self.group_current(StatusGroup::Untracked.id())))
        {
            self.graph_pending = false;
            self.graph.refresh();
            return true;
        }
        false
    }

    pub fn demand(&mut self, wanted: Vec<FileKey>) {
        self.wanted = wanted;
        for key in &self.wanted {
            if self.cache.contains_key(key) {
                self.lru.retain(|cached| cached != key);
                self.lru.push_back(key.clone());
            }
        }
        if let Some((key, task)) = &self.diff_task
            && !self.wanted.contains(key)
        {
            task.cancel();
            // A cancelled revalidation must not remove the previous preview.
            let highlighted = self.cache.get(key).is_some_and(|value| {
                value
                    .as_ref()
                    .is_ok_and(|diff| diff.syntax.prepared().is_some_and(|h| !h.is_empty()))
            });
            if !highlighted {
                self.cache_generation.remove(key);
            }
        }
        if self.paused || self.diff_task.is_some() {
            return;
        }
        let Some(key) = self
            .wanted
            .iter()
            .find(|k| !self.cached(k) && !self.key_refreshing(k))
            .cloned()
        else {
            return;
        };
        let service = self.service.clone();
        let config = self.config.clone();
        let target = key.clone();
        let full = self
            .full_diff_groups
            .contains(&items::hash(if key.is_staged() {
                "staged_changes"
            } else {
                "unstaged_changes"
            }));
        let previous_snapshot = self
            .cache
            .get(&key)
            .and_then(|value| value.as_ref().ok())
            .and_then(|diff| diff.snapshot.clone());
        let diff_service = self.diff_service.clone();
        let task = Task::spawn(service.clone(), move |token, tx| {
            if target.is_untracked() && !is_directory(&target.path) {
                let result =
                    diff_service
                        .untracked_preview(&target.path, &token)
                        .map(|mut file| {
                            // Normalize only the presentation text, preserving snapshot bytes.
                            if !file.text.is_empty() && !file.text.ends_with('\n') {
                                file.text.push('\n');
                            }
                            let lines = crate::view_model::syntax::line_range_iterator(&file.text)
                                .map(|(range, _)| range)
                                .collect();
                            let highlights = (file.text.len() <= 1024 * 1024
                                && file.text.lines().all(|l| l.len() <= 16 * 1024))
                            .then(|| {
                                crate::view_model::syntax::highlight_blame_file(
                                    &config,
                                    &file.path.to_string_lossy(),
                                    file.text.clone(),
                                )
                            });
                            let mut preview = UntrackedPreview {
                                file,
                                lines,
                                highlights,
                            };
                            if preview.bytes() > 32 * 1024 * 1024 {
                                preview.highlights = None;
                            }
                            preview
                        });
                let event = match result {
                    Ok(preview) => Event::Preview(target, preview),
                    Err(error) => Event::Failed(Some(target), error),
                };
                let _ = tx.batch(event);
                return;
            }
            if target.is_untracked() {
                let result = service.directory(&target.path, &token);
                let event = match result {
                    Ok(paths) => Event::Directory(target, paths),
                    Err(error) => Event::Failed(Some(target), error),
                };
                let _ = tx.batch(event);
                return;
            }
            match diff_service.load(&target, full, &token) {
                Ok(diff) => {
                    let mut diff = DiffPresentation::background(diff);
                    // Compare raw source bytes on the worker, not in a draw/update.
                    if previous_snapshot == diff.snapshot {
                        diff.reuse_snapshot(previous_snapshot.clone());
                    }
                    if tx
                        .batch(Event::DiffLoaded(target.clone(), diff.clone()))
                        .is_err()
                    {
                        return;
                    }
                    // Keep huge/minified hunks plain. Never parse/highlight in a draw call.
                    if diff.text.len() <= 1024 * 1024
                        && diff.text.lines().all(|l| l.len() <= 16 * 1024)
                    {
                        let source = Rc::new(diff.clone());
                        for (file_i, file) in source.file_diffs.iter().enumerate() {
                            for hunk_i in 0..file.hunks.len() {
                                if token.load(Ordering::Relaxed) {
                                    return;
                                }
                                if source.hunk_content(file_i, hunk_i).len() > 64 * 1024 {
                                    continue;
                                }
                                let spans = crate::view_model::syntax::compute_hunk(
                                    &config, &source, file_i, hunk_i,
                                );
                                diff.syntax.insert((file_i, hunk_i), spans);
                            }
                        }
                    }
                    if !token.load(Ordering::Relaxed) {
                        let _ = tx.batch(Event::DiffLoaded(target, diff));
                    }
                }
                Err(e) => {
                    let _ = tx.batch(Event::Failed(Some(target), e));
                }
            }
        });
        self.diff_task = Some((key, task));
    }

    pub fn poll(&mut self) -> bool {
        self.graph_changed = self.graph.poll();
        let mut changed = self.graph_changed;
        let mut events = Vec::new();
        let (mut status_done, mut diff_done) = (false, false);
        for (is_status, task) in self
            .status_task
            .iter_mut()
            .map(|t| (true, t))
            .chain(self.diff_task.iter_mut().map(|(_, t)| (false, t)))
        {
            for _ in 0..4 {
                match task.poll() {
                    Some(Event::Done) => {
                        if is_status {
                            status_done = true;
                        } else {
                            diff_done = true;
                        }
                        break;
                    }
                    Some(event) => events.push((false, event)),
                    None => break,
                }
            }
        }
        for (cancelled, event) in events {
            if cancelled {
                continue;
            }
            match &event {
                Event::Tracked(_)
                | Event::Untracked(_)
                | Event::Extras(_)
                | Event::Directory(..)
                | Event::Failed(None, _) => self.structure_changed = true,
                Event::DiffLoaded(key, _)
                | Event::Preview(key, _)
                | Event::Failed(Some(key), _) => {
                    self.changed_files.insert(key.clone());
                }
                Event::Done => (),
            }
            match event {
                Event::Tracked(mut snapshot) => {
                    snapshot.untracked = self.snapshot.untracked.clone();
                    if let Some(scope) = self.active_scope {
                        let column = usize::from(
                            scope == StatusGroup::Unstaged.id()
                                || scope == StatusGroup::Changes.id(),
                        );
                        let mut entries: BTreeMap<PathBuf, [u8; 2]> = self
                            .snapshot
                            .entries
                            .iter()
                            .map(|e| (e.path.clone(), e.xy))
                            .collect();
                        for xy in entries.values_mut() {
                            xy[column] = b'.';
                        }
                        for entry in snapshot.entries {
                            entries.entry(entry.path).or_insert(*b"..")[column] = entry.xy[column];
                        }
                        self.snapshot.entries = entries
                            .into_iter()
                            .filter(|(_, xy)| *xy != *b"..")
                            .map(|(path, xy)| Entry { path, xy })
                            .collect();
                        self.snapshot.branch = snapshot.branch;
                    } else {
                        self.snapshot = snapshot;
                    }
                    for name in ["unstaged_changes", "staged_changes"] {
                        let group = items::hash(name);
                        if self.active_scope.is_none_or(|scope| {
                            scope == group
                                || (scope == StatusGroup::Changes.id()
                                    && name == "unstaged_changes")
                        }) {
                            self.snapshot_versions.insert(group, self.generation);
                        }
                    }
                    self.tracked_ready = true;
                    self.stale = false;
                    changed = true;
                }
                Event::Untracked(paths) => {
                    self.snapshot.untracked = paths;
                    self.directories
                        .retain(|path, _| self.snapshot.untracked.contains(path));
                    self.directory_generation
                        .retain(|path, _| self.directories.contains_key(path));
                    self.directory_lru
                        .retain(|path| self.directories.contains_key(path));
                    self.previews.retain(|path, _| {
                        self.snapshot
                            .untracked
                            .iter()
                            .any(|root| path == root || path.starts_with(root))
                    });
                    self.preview_generation
                        .retain(|path, _| self.previews.contains_key(path));
                    self.untracked_ready = true;
                    self.snapshot_versions
                        .insert(StatusGroup::Untracked.id(), self.generation);
                    changed = true;
                }
                Event::Extras(mut extra) => {
                    if let Some(previous) = &mut self.extras {
                        if self.active_scope == Some(StatusGroup::Stashes.id()) {
                            extra.commits = std::mem::take(&mut previous.commits);
                        }
                        if self.active_scope == Some(StatusGroup::RecentCommits.id()) {
                            extra.stashes = std::mem::take(&mut previous.stashes);
                        }
                    }
                    self.extras = Some(extra);
                    for name in ["stashes", "recent_commits"] {
                        let group = items::hash(name);
                        if self.active_scope.is_none_or(|scope| {
                            scope == group
                                || (scope == StatusGroup::Changes.id()
                                    && name == "unstaged_changes")
                        }) {
                            self.snapshot_versions.insert(group, self.generation);
                        }
                    }
                    changed = true;
                }
                Event::DiffLoaded(key, diff) => {
                    self.store(key, Ok(Rc::new(diff)));
                    changed = true;
                }
                Event::Preview(key, preview) => {
                    self.preview_generation
                        .insert(key.path.clone(), self.generation);
                    self.previews.insert(key.path.clone(), Ok(Rc::new(preview)));
                    self.trim_previews(&key.path);
                    changed = true;
                }
                Event::Directory(key, paths) => {
                    self.directory_generation
                        .insert(key.path.clone(), self.generation);
                    self.directories.insert(key.path.clone(), Ok(paths));
                    self.trim_directories(&key.path);
                    changed = true;
                }
                Event::Failed(Some(key), error) => {
                    if key.is_untracked() && !is_directory(&key.path) {
                        self.preview_generation
                            .insert(key.path.clone(), self.generation);
                        self.previews.insert(key.path.clone(), Err(error));
                        self.trim_previews(&key.path);
                    } else if key.is_untracked() {
                        self.directory_generation
                            .insert(key.path.clone(), self.generation);
                        self.directories.insert(key.path.clone(), Err(error));
                        self.trim_directories(&key.path);
                    } else {
                        self.store(key, Err(error));
                    }
                    changed = true;
                }
                Event::Failed(None, error) => {
                    self.error = Some(error);
                    changed = true;
                }
                Event::Done => (),
            }
        }
        if status_done {
            self.status_task = None;
            if !self.pending_refresh && self.error.is_none() {
                self.stale = false;
            }
            self.refreshed = Instant::now();
            changed = true;
        }
        if diff_done {
            self.diff_task = None;
            changed = true;
        }
        if self.config.general.refresh_on_file_change.enabled
            && self.status_task.is_none()
            && self.refreshed.elapsed() > Duration::from_secs(10)
        {
            self.refresh();
            changed = true;
        }
        self.start_status();
        changed
    }

    fn untracked_path_current(&self, path: &Path) -> bool {
        self.group_current(StatusGroup::Untracked.id())
            && path.ancestors().skip(1).all(|parent| {
                self.directory_generation.get(parent).is_none_or(|version| {
                    *version == self.generation
                        || !self.snapshot.untracked.iter().any(|p| p == parent)
                })
            })
    }

    pub(crate) fn target_current(&self, target: &ItemData) -> bool {
        if self.paused {
            return false;
        }
        match target {
            ItemData::LazyFile { key, .. } => !self.key_refreshing(key),
            ItemData::ChangeBlock { diff, .. }
            | ItemData::Delta { diff, .. }
            | ItemData::Hunk { diff, .. }
            | ItemData::HunkLine { diff, .. } => self.cache_is_current(diff),
            ItemData::AllChanges(paths) | ItemData::ChangesDirectory { paths, .. } => {
                self.group_current(StatusGroup::Unstaged.id())
                    && self.group_current(StatusGroup::Untracked.id())
                    && paths
                        .untracked
                        .iter()
                        .all(|path| self.untracked_path_current(path))
            }
            ItemData::AllUnstaged(_) => self.group_current(StatusGroup::Unstaged.id()),
            ItemData::AllStaged(_) => self.group_current(StatusGroup::Staged.id()),
            ItemData::Untracked(path) => self.untracked_path_current(path),
            ItemData::UntrackedLine { preview, .. } => {
                self.untracked_path_current(&preview.file.path)
            }
            ItemData::UntrackedDirectory { paths, .. } => {
                self.group_current(StatusGroup::Untracked.id())
                    && paths.iter().all(|path| self.untracked_path_current(path))
            }
            ItemData::AllUntracked(_) => self.group_current(StatusGroup::Untracked.id()),
            ItemData::Directory { staged, .. } => self.group_current(items::hash(if *staged {
                "staged_changes"
            } else {
                "unstaged_changes"
            })),
            ItemData::Stash { .. } => self.group_current(StatusGroup::Stashes.id()),
            ItemData::Commit { .. } => !self.graph_pending && self.graph.ready(),
            ItemData::GroupTitle { count: None, .. } => false,
            _ => !self.stale,
        }
    }

    pub(crate) fn action_diff(
        &self,
        key: &FileKey,
    ) -> Option<Result<Rc<DiffPresentation>, String>> {
        if self.key_refreshing(key) || self.paused || !self.cached(key) {
            None
        } else {
            self.cache.get(key).cloned()
        }
    }

    pub(crate) fn key_for_diff(&self, diff: &Rc<DiffPresentation>) -> Option<FileKey> {
        self.cache
            .iter()
            .find(|(_, value)| value.as_ref().is_ok_and(|d| Rc::ptr_eq(d, diff)))
            .map(|(key, _)| key.clone())
    }

    pub(crate) fn cache_is_current(&self, diff: &Rc<DiffPresentation>) -> bool {
        !self.paused
            && self.cache.iter().any(|(key, value)| {
                !self.key_refreshing(key)
                    && self.cached(key)
                    && value.as_ref().is_ok_and(|cached| Rc::ptr_eq(cached, diff))
            })
    }

    pub(crate) fn loaded_key(&self, id: u64) -> Option<FileKey> {
        self.cache.keys().find(|key| key.id() == id).cloned()
    }

    fn trim_directories(&mut self, keep: &Path) {
        if self
            .directories
            .get(keep)
            .and_then(|entry| entry.as_ref().ok())
            .is_some_and(|paths| {
                paths
                    .iter()
                    .map(|p| p.as_os_str().len() + std::mem::size_of::<PathBuf>())
                    .sum::<usize>()
                    > 32 * 1024 * 1024
            })
        {
            self.directories.insert(
                keep.to_path_buf(),
                Err(
                    "Directory preview exceeds 32 MiB; select a smaller path or use external Git"
                        .into(),
                ),
            );
        }
        self.directory_lru.retain(|path| path != keep);
        self.directory_lru.push_back(keep.to_path_buf());
        while self.directories.len() > 32
            || self
                .directories
                .iter()
                .map(|(path, entries)| {
                    path.as_os_str().len()
                        + entries.as_ref().map_or_else(
                            |error| error.len(),
                            |paths| {
                                paths
                                    .iter()
                                    .map(|p| p.as_os_str().len() + std::mem::size_of::<PathBuf>())
                                    .sum::<usize>()
                            },
                        )
                })
                .sum::<usize>()
                > 32 * 1024 * 1024
        {
            let Some(old) = self.directory_lru.pop_front() else {
                break;
            };
            self.directories.remove(&old);
            self.directory_generation.remove(&old);
        }
    }

    fn trim_previews(&mut self, keep: &Path) {
        while self.previews.len() > 32
            || self
                .previews
                .values()
                .filter_map(|v| v.as_ref().ok())
                .map(|p| p.bytes())
                .sum::<usize>()
                > 32 * 1024 * 1024
        {
            let Some(old) = self.previews.keys().find(|p| p.as_path() != keep).cloned() else {
                break;
            };
            self.changed_files.insert(FileKey {
                path: old.clone(),
                scope: crate::repository::status::FileScope::Untracked,
            });
            self.previews.remove(&old);
            self.preview_generation.remove(&old);
            self.preview_generation.remove(&old);
        }
    }

    fn cached(&self, key: &FileKey) -> bool {
        if key.is_untracked() && !is_directory(&key.path) {
            self.preview_generation.get(&key.path) == Some(&self.generation)
        } else if key.is_untracked() {
            self.directory_generation.get(&key.path) == Some(&self.generation)
        } else {
            self.cache_generation.get(key) == Some(&self.generation)
        }
    }

    #[cfg(test)]
    pub(crate) fn cached_diffs(&self) -> usize {
        self.cache.len()
    }

    fn store(&mut self, key: FileKey, mut value: Result<Rc<DiffPresentation>, String>) {
        self.lru.retain(|k| k != &key);
        self.lru.push_back(key.clone());
        self.cache_generation.insert(key.clone(), self.generation);
        // Preserve syntax for identical patches, while always replacing the
        // source snapshot (HEAD/index/raw worktree may have changed).
        if let (Some(Ok(old)), Ok(new)) = (self.cache.get(&key), &mut value)
            && old.text == new.text
            && old.syntax.prepared().map_or(0, |h| h.len())
                >= new.syntax.prepared().map_or(0, |h| h.len())
        {
            Rc::make_mut(new).syntax = old.syntax.clone();
        }
        self.cache.insert(key, value);
        // Includes a conservative allowance for parsed items and token spans.
        while self.cache.len() > 32
            || self
                .cache
                .values()
                .filter_map(|v| v.as_ref().ok())
                .map(|d| {
                    d.snapshot.as_ref().map_or(0, |s| s.estimated_bytes())
                        + (d.text.len() + d.canonical.as_ref().map_or(0, |patch| patch.text.len()))
                            .saturating_mul(4)
                        + d.syntax.prepared().map_or(0, |h| {
                            h.values().map(|v| v.estimated_bytes()).sum::<usize>()
                        })
                })
                .sum::<usize>()
                > CACHE_LIMIT
        {
            let Some(old) = self.lru.pop_front() else {
                break;
            };
            self.changed_files.insert(old.clone());
            self.cache.remove(&old);
            self.cache_generation.remove(&old);
        }
    }

    pub fn status_label(&self) -> String {
        if self.paused {
            "Git operation in progress".into()
        } else if self.error.is_some() {
            "Error · refresh to retry".into()
        } else if self.stale {
            "Refreshing…".into()
        } else if self.diff_task.is_some() {
            "Loading diff…".into()
        } else if self.graph.is_loading()
            && self.tracked_ready
            && self.untracked_ready
            && self.status_task.is_none()
        {
            "Loading graph…".into()
        } else if !self.untracked_ready {
            "Loading untracked…".into()
        } else if self.status_task.is_some() {
            "Loading metadata…".into()
        } else {
            "Ready".into()
        }
    }

    #[cfg(test)]
    pub fn label(&self) -> String {
        let staged = self
            .snapshot
            .entries
            .iter()
            .filter(|e| e.xy[0] != b'.')
            .count();
        let unstaged = self
            .snapshot
            .entries
            .iter()
            .filter(|e| e.xy[1] != b'.')
            .count();
        format!(
            "{} | staged {staged} | unstaged {unstaged} | untracked {} | {}{}",
            self.snapshot.branch,
            if self.untracked_ready {
                self.snapshot.untracked.len().to_string()
            } else {
                "...".into()
            },
            if self.paused {
                "Git operation in progress"
            } else if self.error.is_some() {
                "Error: Refresh to retry"
            } else if self.stale {
                "Refreshing (stale)"
            } else if self.status_task.is_some() {
                "Loading metadata"
            } else {
                "Ready"
            },
            if self.diff_task.is_some() {
                " | Loading diff"
            } else {
                ""
            }
        )
    }

    pub fn items(&self) -> Vec<Item> {
        self.project_items()
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, Duration, Instant, Ordering, PathBuf, parse_status, run, thread};
    use std::process::Command;

    #[test]
    fn porcelain_paths_are_nul_framed_and_conflicts_are_preserved() {
        let status = parse_status(b"# branch.head main\0# future.extension ignored\x001 MM N... 100644 100644 100644 a b dir/a b\n.cc\0u UU N... 100644 100644 100644 100644 a b c conflict\0? new dir/\0").unwrap();
        assert_eq!(status.branch, "main");
        assert_eq!(status.entries[0].path, PathBuf::from("dir/a b\n.cc"));
        assert_eq!(status.entries[0].xy, *b"MM");
        assert_eq!(status.entries[1].xy, *b"UU");
        assert_eq!(status.untracked, vec![PathBuf::from("new dir/")]);
        assert!(parse_status(b"1 M broken\0").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn raw_paths_and_terminal_control_characters() {
        use std::os::unix::ffi::OsStrExt;
        let status = parse_status(b"? bad-\xff\x1b[31m\0").unwrap();
        assert_eq!(
            status.untracked[0].as_os_str().as_bytes(),
            b"bad-\xff\x1b[31m"
        );
        assert!(!crate::utils::display::display_path(&status.untracked[0]).contains('\x1b'));
    }

    #[test]
    fn rename_record_consumes_its_second_path() {
        let status = parse_status(
            b"2 R. N... 100644 100644 100644 a b R100 new name\0old name\0? untracked\0",
        )
        .unwrap();
        assert_eq!(status.entries[0].path, PathBuf::from("new name"));
        assert_eq!(status.untracked.len(), 1);
    }

    #[test]
    fn cancelled_query_does_not_start_a_process() {
        let cancel = AtomicBool::new(true);
        assert_eq!(
            run(Command::new("does-not-exist"), &cancel, 10).unwrap_err(),
            "Cancelled"
        );
    }

    #[test]
    fn output_budget_is_enforced_without_partial_success() {
        let mut cmd = Command::new("git");
        cmd.arg("--version");
        assert!(
            run(cmd, &AtomicBool::new(false), 4)
                .unwrap_err()
                .contains("limit")
        );
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_a_query_terminates_its_process_group() {
        let token = Arc::new(AtomicBool::new(false));
        let cancel = token.clone();
        let trigger = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            cancel.store(true, Ordering::Relaxed);
        });
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30"]);
        let start = Instant::now();
        assert_eq!(run(cmd, &token, 100).unwrap_err(), "Cancelled");
        trigger.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}

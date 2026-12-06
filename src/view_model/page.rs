use crate::error::Error;
use crate::view_model::document::item::ItemData;
use crate::view_model::groups::StatusGroup;

use crate::{
    Result,
    config::Config,
    view_model::document::{ItemId, hash},
};

use crate::Item;
use regex::{Regex, RegexBuilder};
use std::collections::HashSet;
use std::iter::successors;
use std::sync::Arc;

mod content;
mod document;
mod folding;
mod navigation;
mod review;
mod sticky;
mod viewport;
use document::Document;
use folding::Folding;
use navigation::Navigation;
use viewport::Viewport;
pub(crate) mod split;
use review::{PendingReview, SelectionChange};

/// Shared geometry contract: the terminal adapter measures with the same layout
/// used to draw. Implementations must be read-only and honor the page width.
pub(crate) trait DocumentLayout {
    fn height(&self, page: &PageViewModel, item: usize) -> u16;
    fn matches(&self, page: &PageViewModel, item: usize, matcher: &Regex) -> bool;
}

const BOTTOM_CONTEXT_LINES: usize = 2;

#[derive(Copy, Clone, Debug)]
pub(crate) enum NavMode {
    Normal,
    Siblings { depth: usize },
    IncludeSubLines,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Scroll {
    item_anchor: usize,
    offset: usize,
}

/// An item by its id, and which of the items sharing that id it is.
type Key = (ItemId, usize);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SearchDirection {
    Forward,
    Backward,
}

impl SearchDirection {
    fn reverse(self) -> Self {
        match self {
            SearchDirection::Forward => SearchDirection::Backward,
            SearchDirection::Backward => SearchDirection::Forward,
        }
    }
}

/// The search to repeat, as `n` and `N` do in vim.
struct Search {
    query: String,
    matcher: Regex,
    direction: SearchDirection,
}

/// Compiles `query` as a regex, ignoring case unless the query has uppercase in
/// it.
pub(crate) fn matcher(query: &str) -> Result<Regex> {
    RegexBuilder::new(query)
        .case_insensitive(!has_uppercase(query))
        .build()
        .map_err(Error::InvalidSearchRegex)
}

/// Whether the query asks for a case of its own. Skips e.g. `\W`, `\S`.
fn has_uppercase(query: &str) -> bool {
    let mut chars = query.chars();

    while let Some(char) = chars.next() {
        match char {
            '\\' => _ = chars.next(),
            _ if char.is_uppercase() => return true,
            _ => (),
        }
    }

    false
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum FoldMode {
    #[default]
    Default,
    Collapsed,
    Expanded,
    Files,
}

pub(crate) use content::PageContent;

pub(crate) struct PageViewModel {
    layout: std::rc::Rc<dyn DocumentLayout>,
    navigation: Navigation,
    viewport: Viewport,
    config: Arc<Config>,
    refresh_items: Box<dyn Fn() -> Result<Vec<Item>>>,
    document: Document,
    folding: Folding,
    pub(crate) content: PageContent,
    pub(crate) wrap_lines: bool,
    pub(crate) line_numbers: bool,
    pub(crate) side_by_side: bool,
    split_new: bool,
    unified_items: Option<Vec<Item>>,
    pending_review: Option<PendingReview>,
    search: Option<Search>,
    covered: bool,
}

impl PageViewModel {
    pub(crate) fn cover(&mut self) {
        // Synchronous compatibility pages own no subscriptions. They must still
        // refresh after writes while another page is on top.
        if matches!(self.content, PageContent::Static) {
            return;
        }
        self.covered = true;
        self.content.suspend();
    }

    pub(crate) fn activate(&mut self) {
        if self.covered {
            self.covered = false;
            self.content.activate();
        }
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        self.viewport.size
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn document(&self) -> &[Item] {
        &self.document.items
    }

    pub(crate) fn cursor_index(&self) -> usize {
        self.navigation.cursor
    }

    pub(crate) fn has_selection(&self) -> bool {
        !self.navigation.gap
    }

    pub(crate) fn prefers_new_side(&self) -> bool {
        self.split_new
    }

    pub(crate) fn new(
        layout: std::rc::Rc<dyn DocumentLayout>,
        config: Arc<Config>,
        size: (u16, u16),
        refresh_items: Box<dyn Fn() -> Result<Vec<Item>>>,
    ) -> Result<Self> {
        let collapsed = config
            .general
            .collapsed_sections
            .clone()
            .into_iter()
            .map(hash)
            .collect();

        let wrap_lines = config.general.wrap_lines;
        let line_numbers = config.general.unified_line_numbers;
        let mut page = Self {
            layout,
            navigation: Navigation::default(),
            viewport: Viewport::new(size),
            config,
            refresh_items,
            document: Document::default(),
            folding: Folding::new(collapsed),
            content: PageContent::Static,
            wrap_lines,
            line_numbers,
            side_by_side: false,
            split_new: true,
            unified_items: None,
            pending_review: None,
            search: None,
            covered: false,
        };

        page.document.items = (page.refresh_items)()?;
        page.document.reindex();

        // Capture synchronous sources' initial fold state; resource-backed
        // sources also consult the defaults of newly arriving items.
        page.folding.extend_defaults(
            page.document
                .items
                .iter()
                .filter(|item| item.default_collapsed)
                .map(|item| item.id),
        );

        page.invalidate();
        page.update_cursor();

        page.navigation.cursor = page
            .find_first_hunk()
            .or_else(|| page.find_item(|item| !item.unselectable))
            .unwrap_or(0);

        Ok(page)
    }

    fn find_first_hunk(&mut self) -> Option<usize> {
        self.find_item(|item| !item.unselectable && matches!(item.data, ItemData::Hunk { .. }))
    }

    pub(crate) fn select_next(&mut self, nav_mode: NavMode) {
        self.navigation.cursor = self.find_next(nav_mode);
        self.navigation.gap = false;
        self.scroll_fit_end();
        self.scroll_fit_start();
    }

    /// Scrolls up until the cursor is on page, keeping as many lines above it
    /// as it is deep, so that the headers it sits under stay in view.
    fn scroll_fit_start(&mut self) {
        if self.document.items.is_empty() {
            return;
        }

        let at_cursor = Scroll {
            item_anchor: self.navigation.cursor,
            offset: 0,
        };

        let top = self.retreated(
            at_cursor,
            self.document.items[self.navigation.cursor].depth + self.sticky_header_budget(),
        );
        self.viewport.scroll = self.viewport.scroll.min(top);
    }

    /// Scrolls down until the selection ends on page, keeping
    /// `BOTTOM_CONTEXT_LINES` below it.
    fn scroll_fit_end(&mut self) {
        if self.document.items.is_empty() {
            return;
        }

        let last = self.last_selected();
        let at_last_line = Scroll {
            item_anchor: last,
            offset: self.item_height(last).saturating_sub(1),
        };

        let bottom = self.retreated(at_last_line, self.rows_above_context());
        self.viewport.scroll = self.viewport.scroll.max(bottom);
    }

    /// The last row the content may occupy before running into the bottom
    /// context lines.
    fn rows_above_context(&self) -> usize {
        (self.viewport.size.1 as usize)
            .saturating_sub(BOTTOM_CONTEXT_LINES + 1 + self.sticky_header_budget())
    }

    /// The last item of the selection: the cursor, or the end of the subtree
    /// it heads.
    fn last_selected(&self) -> usize {
        let depth = self.document.items[self.navigation.cursor].depth;

        let last = self.document.items[self.navigation.cursor + 1..]
            .iter()
            .position(|item| item.depth <= depth)
            .map_or(self.document.items.len() - 1, |offset| {
                self.navigation.cursor + offset
            });

        // A collapsed section within the selection stands in for its contents.
        self.hidden_by(last, depth).unwrap_or(last)
    }

    pub(crate) fn find_next(&mut self, nav_mode: NavMode) -> usize {
        self.visible_from(self.navigation.cursor)
            .skip(usize::from(!self.navigation.gap))
            .find(|&item_i| self.nav_filter(item_i, nav_mode))
            .unwrap_or(self.navigation.cursor)
    }

    /// Whether `item_i` may be selected, disregarding whether it is hidden by
    /// a collapsed ancestor.
    fn nav_filter(&self, item_i: usize, nav_mode: NavMode) -> bool {
        let item = &self.document.items[item_i];
        match nav_mode {
            NavMode::Normal => {
                let is_sub_line = matches!(
                    item.data,
                    ItemData::HunkLine { .. }
                        | ItemData::SplitLine(_)
                        | ItemData::BlameCodeLine { .. }
                );
                !item.unselectable && !is_sub_line
            }
            NavMode::Siblings { depth } => {
                !item.unselectable && item.data.is_section() && item.depth <= depth
            }
            NavMode::IncludeSubLines => !item.unselectable,
        }
    }

    fn is_selectable(&self, item_i: usize, nav_mode: NavMode) -> bool {
        self.is_visible(item_i) && self.nav_filter(item_i, nav_mode)
    }

    pub(crate) fn select_previous(&mut self, nav_mode: NavMode) {
        self.navigation.cursor = self.find_previous(nav_mode);
        self.navigation.gap = false;
        self.scroll_fit_start();
    }

    fn find_previous(&mut self, nav_mode: NavMode) -> usize {
        self.visible_before(self.navigation.cursor)
            .find(|&item_i| self.nav_filter(item_i, nav_mode))
            .unwrap_or(self.navigation.cursor)
    }

    pub(crate) fn scroll_view_half_page_up(&mut self) {
        let half_viewport = self.viewport.size.1 as usize / 2;
        self.scroll_view_up(half_viewport);
    }

    pub(crate) fn scroll_view_half_page_down(&mut self) {
        let half_viewport = self.viewport.size.1 as usize / 2;
        self.scroll_view_down(half_viewport);
    }

    pub(crate) fn scroll_view_up(&mut self, lines: usize) {
        self.retreat(lines);
    }

    pub(crate) fn scroll_view_down(&mut self, lines: usize) {
        self.advance(lines);
        self.clamp_scroll();
    }

    pub(crate) fn toggle_section(&mut self) -> Result<()> {
        let selected = self.get_selected_item();

        if selected.data.is_section() {
            let id = selected.id;
            let collapse = !self.is_collapsed(selected);
            self.folding.set_override(id, collapse);

            // Only the toggled section's own height changes, by gaining or
            // losing its `…`. Everything else lays out from its own content at
            // an unchanged width, so those memoized heights still hold.
            self.viewport.item_heights.get_mut()[self.navigation.cursor] = None;

            // Collapsing the section the viewport sits in takes it along.
            self.fit_anchor();
        }

        self.clamp_scroll();
        Ok(())
    }

    pub(crate) fn switch_group(&mut self, previous: bool) {
        if self.navigation.switch_group(&self.document, previous) {
            self.viewport.scroll = Scroll {
                item_anchor: self.navigation.cursor,
                offset: 0,
            };
            self.clamp_scroll();
        }
    }

    pub(crate) fn set_fold(&mut self, collapsed: bool) {
        if self.document.items.is_empty() {
            return;
        }
        let mut target = self.navigation.cursor;
        if !self.document.items[target].data.is_section() {
            let depth = self.document.items[target].depth;
            let Some(parent) = (0..target).rev().find(|&i| {
                self.document.items[i].depth < depth && self.document.items[i].data.is_section()
            }) else {
                return;
            };
            target = parent;
        }
        if collapsed
            && target == self.navigation.cursor
            && self.is_collapsed(&self.document.items[target])
        {
            let depth = self.document.items[target].depth;
            if let Some(parent) = (0..target).rev().find(|&i| {
                self.document.items[i].depth < depth && self.document.items[i].data.is_section()
            }) {
                target = parent;
            }
        }
        self.folding
            .set_override(self.document.items[target].id, collapsed);
        self.viewport.item_heights.get_mut()[target] = None;
        if collapsed {
            self.navigation.cursor = target;
            self.navigation.gap = false;
        }
        self.fit_anchor();
        self.clamp_scroll();
    }

    pub(crate) fn status_label(&self) -> String {
        self.content.status_label()
    }

    pub(crate) fn fold(&mut self, mode: FoldMode, group: bool) {
        if self.document.items.is_empty() {
            return;
        }
        let items =
            group.then(|| &self.document.items[self.document.root_range(self.navigation.cursor)]);
        self.folding.apply(mode, items);
        if let Some(parent) = self.hidden_by(self.navigation.cursor, 0) {
            self.navigation.cursor = parent;
        }
        self.invalidate();
        self.navigation.gap = false;
    }

    pub(crate) fn current_group(&self) -> Option<u64> {
        self.group_for(self.navigation.cursor)
            .filter(|id| self.content.groups().iter().any(|(group, _)| group == id))
    }

    pub(crate) fn group_for(&self, index: usize) -> Option<u64> {
        let end = self
            .document
            .top_level_sections
            .partition_point(|&at| at <= index);
        end.checked_sub(1)
            .map(|i| self.document.items[self.document.top_level_sections[i]].id)
    }

    pub(crate) fn focus_semantic_group(&mut self, legacy: StatusGroup, modern: StatusGroup) {
        let group = if self.content.status().is_some() {
            modern
        } else {
            legacy
        }
        .id();
        if let Some(index) = self
            .content
            .groups()
            .iter()
            .position(|(id, _)| *id == group)
        {
            self.focus_group(index);
        }
    }

    pub(crate) fn command_groups(&self) -> [Option<&'static str>; 5] {
        let groups = self.content.groups();
        std::array::from_fn(|index| groups.get(index).map(|(_, name)| *name))
    }

    pub(crate) fn focus_group_name(&self, index: usize) -> Option<&'static str> {
        self.content.groups().get(index).map(|(_, name)| *name)
    }

    pub(crate) fn focus_group(&mut self, index: usize) {
        if let Some((id, _)) = self.content.groups().get(index)
            && let Some(&at) = self.document.headings.get(id)
        {
            self.navigation.cursor = at;
            self.navigation.gap = false;
            self.viewport.scroll = Scroll {
                item_anchor: at,
                offset: 0,
            };
            self.clamp_scroll();
        }
    }

    pub(crate) fn current_group_name(&self) -> &'static str {
        let current = self.current_group();
        self.content
            .groups()
            .into_iter()
            .find(|(id, _)| Some(*id) == current)
            .map_or(self.content.title(), |(_, name)| name)
    }

    pub(crate) fn view_supported(&self) -> bool {
        self.current_group()
            .is_some_and(|group| self.content.tree_supported(group))
    }

    pub(crate) fn tree_at(&self, index: usize) -> bool {
        self.group_for(index)
            .is_some_and(|group| self.content.tree_for(group))
    }

    pub(crate) fn current_tree(&self) -> bool {
        self.current_group()
            .is_some_and(|group| self.content.tree_for(group))
    }

    pub(crate) fn set_tree(&mut self, tree: bool) {
        if let Some(group) = self.current_group()
            && let Some(items) = self.content.set_tree(group, tree)
        {
            self.replace_background_items(items);
        }
    }

    pub(crate) fn diff_mode_supported(&self) -> bool {
        self.content.diff_supported(self.current_group())
    }

    pub(crate) fn full_diff(&self) -> bool {
        self.content.full_diff(self.current_group())
    }

    pub(crate) fn set_full_diff(&mut self, full: bool) {
        if let Some(items) = self.content.set_full_diff(self.current_group(), full) {
            self.replace_background_items(items);
        }
    }

    pub(crate) fn load_more_graph(&mut self) {
        if matches!(self.get_selected_item().data, ItemData::GraphMore) {
            self.select_previous(NavMode::Normal);
        }
        self.content.load_more_graph();
    }

    pub(crate) fn load_more_refs(&mut self, group: usize) {
        if let Some(items) = self.content.load_more_refs(group) {
            self.replace_background_items(items);
        }
    }

    pub(crate) fn toggle_tree(&mut self) {
        self.set_tree(!self.current_tree());
    }

    pub(crate) fn refresh_group(&mut self) -> Result<()> {
        if let Some(items) = self.content.refresh_group(self.current_group()) {
            self.replace_background_items(items);
            Ok(())
        } else {
            self.refresh(false)
        }
    }

    pub(crate) fn target_current(&self) -> bool {
        self.pending_review.is_none() && self.content.target_current(&self.get_selected_item().data)
    }

    pub(crate) fn has_worktree_changes(&self) -> bool {
        self.document.items.iter().any(|item| match &item.data {
            ItemData::AllChanges(paths) => !paths.is_empty(),
            ItemData::AllUnstaged(count) => *count > 0,
            ItemData::AllUntracked(paths) => !paths.is_empty(),
            ItemData::GroupTitle { count: None, .. } => true,
            _ => false,
        })
    }

    pub(crate) fn group_loaded_nonempty(&self) -> bool {
        !matches!(
            self.get_selected_item().data,
            ItemData::AllUnstaged(0)
                | ItemData::AllStaged(0)
                | ItemData::GroupTitle {
                    count: None | Some(0),
                    ..
                }
        ) && !matches!(&self.get_selected_item().data, ItemData::AllUntracked(paths) if paths.is_empty())
            && !matches!(&self.get_selected_item().data, ItemData::AllChanges(paths) if paths.is_empty())
    }

    fn selection_change_kind(&self) -> SelectionChange {
        match self.get_selected_item().data {
            ItemData::ChangeBlock { .. } => SelectionChange::Block,
            ItemData::HunkLine { .. } => SelectionChange::Line,
            ItemData::Hunk { .. } => SelectionChange::Hunk,
            ItemData::Delta { .. } | ItemData::LazyFile { .. } | ItemData::DetailFile { .. } => {
                SelectionChange::File
            }
            ItemData::Directory { .. } | ItemData::ChangesDirectory { .. } => {
                SelectionChange::Directory
            }
            _ => SelectionChange::Other,
        }
    }

    fn replace_background_subtrees(
        &mut self,
        patches: Vec<crate::view_model::document::SubtreePatch>,
    ) {
        if patches.is_empty() {
            return;
        }
        let mut planned: Vec<_> = patches
            .into_iter()
            .filter_map(|patch| {
                self.document
                    .index(patch.root)
                    .map(|at| (at, patch.root, patch.items))
            })
            .collect();
        planned.sort_by_key(|(at, _, _)| std::cmp::Reverse(*at));
        let reason = self.selection_change_kind();
        let trail = self.trail();
        let anchor_trail = self.trail_at(self.viewport.scroll.item_anchor);
        let original_cursor = self.navigation.cursor;
        let selected_source = self
            .get_selected_item()
            .data
            .diff()
            .and_then(|diff| diff.snapshot.clone());
        let mut source_changed = false;
        let mut topology_changed = false;
        for (start, id, mut items) in planned {
            let end = self.document.ends[start];
            let base = self.document.items[start].depth;
            let relative = items.first().map_or(base, |item| item.depth);
            for item in &mut items {
                item.depth = base + item.depth.saturating_sub(relative);
            }
            if let Some(source) = &mut self.unified_items {
                if let Some(at) = source.iter().position(|item| item.id == id) {
                    let depth = source[at].depth;
                    let stop = source[at + 1..]
                        .iter()
                        .position(|item| item.depth <= depth)
                        .map_or(source.len(), |n| at + 1 + n);
                    source.splice(at..stop, items.clone());
                }
                items = split::project(&items);
            }
            if original_cursor >= start
                && original_cursor < end
                && let Some(old) = &selected_source
            {
                source_changed |= items
                    .iter()
                    .find_map(|item| item.data.diff())
                    .and_then(|diff| diff.snapshot.as_ref())
                    .is_none_or(|new| !std::sync::Arc::ptr_eq(old, new));
            }
            let count = items.len();
            topology_changed |= self.document.replace_range(start..end, items);
            self.viewport.replace_measurements(start..end, count);
        }
        if topology_changed {
            // Only structural changes require one document index pass.
            self.document.reindex();
        }
        if let Some((index, lost)) = self.follow(&trail) {
            self.navigation.cursor = index;
            if lost || source_changed {
                self.navigation.gap = true;
                self.navigation.gap_reason = Some(reason);
                self.navigation.nothing.data =
                    ItemData::Raw(format!("{reason} changed; choose a target"));
            }
        }
        if let Some((index, lost)) = self.follow(&anchor_trail) {
            self.viewport.scroll.item_anchor = index;
            if lost {
                self.viewport.scroll.offset = 0;
            }
        }
        self.fit_anchor();
        if !self.document.items.is_empty() {
            self.viewport.scroll.offset = self.viewport.scroll.offset.min(
                self.item_height(self.viewport.scroll.item_anchor)
                    .saturating_sub(1),
            );
        }
    }

    fn replace_background_items(&mut self, items: Vec<Item>) {
        // Sticky titles are chrome: never use their screen row to reconstruct
        // the document scroll position after an asynchronous update.
        let cursor_row = self
            .raw_viewport_rows(self.size().1 as usize)
            .find(|(i, _)| *i == self.navigation.cursor)
            .map(|(_, row)| row);
        let previous_scroll = self.viewport.scroll;
        let source = self
            .get_selected_item()
            .data
            .diff()
            .and_then(|diff| diff.snapshot.clone());
        let reason = self.selection_change_kind();
        let trail = self.trail();
        let anchor_trail = self.trail_at(self.viewport.scroll.item_anchor);
        self.install_items(items);
        if let Some((cursor, lost)) = self.follow(&trail) {
            self.navigation.cursor = cursor;
            let changed_source = source.as_ref().is_some_and(|source| {
                self.get_selected_item()
                    .data
                    .diff()
                    .and_then(|diff| diff.snapshot.as_ref())
                    .is_none_or(|current| !std::sync::Arc::ptr_eq(source, current))
            });
            if lost || changed_source {
                self.navigation.gap = true;
                self.navigation.gap_reason = Some(reason);
                self.navigation.nothing.data =
                    ItemData::Raw(format!("{reason} changed; choose a target"));
            }
        } else {
            self.navigation.cursor = 0;
        }
        self.navigation.cursor = self
            .navigation
            .cursor
            .min(self.document.items.len().saturating_sub(1));
        let followed_anchor = self.follow(&anchor_trail);
        let anchor_survived = followed_anchor.is_some_and(|(_, lost)| !lost);
        if let Some((anchor, lost)) = followed_anchor {
            self.viewport.scroll = Scroll {
                item_anchor: anchor,
                offset: if lost { 0 } else { previous_scroll.offset },
            };
        }
        if let Some(parent) = self.hidden_by(self.navigation.cursor, 0) {
            self.navigation.cursor = parent;
        }
        self.viewport.item_heights.get_mut().clear();
        self.viewport
            .item_heights
            .get_mut()
            .resize(self.document.items.len(), None);
        if !anchor_survived && let Some(row) = cursor_row {
            self.viewport.scroll = self.retreated(
                Scroll {
                    item_anchor: self.navigation.cursor,
                    offset: 0,
                },
                row,
            );
        }
        self.fit_anchor();
        if !self.document.items.is_empty() {
            self.viewport.scroll.offset = self.viewport.scroll.offset.min(
                self.item_height(self.viewport.scroll.item_anchor)
                    .saturating_sub(1),
            );
        }
        if self
            .document
            .items
            .get(self.navigation.cursor)
            .is_some_and(|i| i.unselectable)
        {
            self.move_from_unselectable(NavMode::Normal);
        }
    }

    pub(crate) fn poll_background(
        &mut self,
        required: Option<&crate::repository::status::FileKey>,
    ) -> bool {
        if self.covered {
            return false;
        }
        let update = self.content.poll();
        let mut changed = update.changed;
        match update.document {
            crate::view_model::document::DocumentChange::Unchanged => (),
            crate::view_model::document::DocumentChange::Replace(items) => {
                self.replace_background_items(items)
            }
            crate::view_model::document::DocumentChange::Subtrees(patches) => {
                self.replace_background_subtrees(patches)
            }
        }
        if update.focus_commit
            && matches!(
                self.get_selected_item().data,
                ItemData::GroupTitle {
                    name: "Commit graph",
                    ..
                }
            )
        {
            self.select_matching(|data| matches!(data, ItemData::Commit { .. }));
        }
        if let Some(target) = update.target {
            match target {
            content::ContentTarget::File(path, line) => self.select_target(&path, line),
            content::ContentTarget::Blame(line) => {
                if !self.select_matching(|data| matches!(data, ItemData::BlameCodeLine { line_num, .. } if *line_num == line)) { self.select_last_matching(|data| matches!(data, ItemData::BlameHeader { blamed_line_num, .. } if *blamed_line_num <= line)); }
            }
        }
        }
        if !self.content.needs_viewport_demand() {
            self.resolve_review_jump();
            return changed;
        }
        let ordered = self.demand_viewport_indices();
        let visible: HashSet<_> = ordered.iter().copied().collect();
        let mut nodes = Vec::new();
        let mut seen = HashSet::new();
        for index in ordered {
            let mut current = Some(index);
            while let Some(index) = current {
                let item = &self.document.items[index];
                if seen.insert(index) {
                    nodes.push(content::VisibleItem {
                        item: item.clone(),
                        expanded: !self.is_collapsed(item),
                        visible: visible.contains(&index),
                    });
                }
                // File containers own their preview; their group ancestors add
                // no demand. Avoid scanning a large flat file list per frame.
                if item.depth == 0
                    || matches!(
                        item.data,
                        ItemData::LazyFile { .. }
                            | ItemData::DetailFile { .. }
                            | ItemData::Delta { .. }
                            | ItemData::Untracked(_)
                            | ItemData::Commit { .. }
                            | ItemData::GraphMore
                    )
                {
                    break;
                }
                current = (0..index)
                    .rev()
                    .find(|&parent| self.document.items[parent].depth < item.depth);
            }
        }
        changed |= self.content.demand(content::PageDemand {
            nodes,
            review: self.pending_review.clone(),
            required: required.cloned(),
            selected: self.get_selected_item().clone(),
        });
        self.resolve_review_jump();
        changed
    }

    #[cfg(test)]
    pub(crate) fn selection_viewport_row(&self) -> Option<usize> {
        self.viewport_rows()
            .find(|(i, _)| *i == self.navigation.cursor)
            .map(|(_, row)| row)
    }

    #[cfg(test)]
    pub(crate) fn loading_label(&self) -> String {
        let label = self
            .content
            .status()
            .map_or_else(|| self.status_label(), |bg| bg.label());
        format!(
            "Fold: {:?} | {} | {label}",
            self.folding.mode(),
            if self.current_tree() { "Tree" } else { "List" }
        )
    }

    /// `acted` says whether the items changed by an action, which likely
    /// took the selected item with it, rather than by a reload.
    pub(crate) fn refresh(&mut self, acted: bool) -> Result<()> {
        if self.covered {
            return Ok(());
        }
        if let Some(items) = self.content.refresh() {
            self.replace_background_items(items);
            return Ok(());
        }
        let trail = self.trail();
        let items = (self.refresh_items)()?;
        self.install_items(items);
        self.invalidate();

        if let Some((cursor, lost)) = self.follow(&trail) {
            self.navigation.cursor = cursor;
            self.navigation.gap |= lost && !acted;
            self.scroll_to_cursor();
        }

        self.update_cursor();
        Ok(())
    }

    fn key(&self, item_i: usize) -> Key {
        self.document.key(item_i)
    }

    fn find_key(&self, key: Key) -> Option<usize> {
        self.document.find_key(key)
    }

    fn trail(&self) -> Vec<(Key, usize)> {
        self.trail_at(self.navigation.cursor)
    }

    fn trail_at(&self, selected: usize) -> Vec<(Key, usize)> {
        if self.document.items.is_empty() {
            return vec![];
        }

        let selected = selected.min(self.document.items.len() - 1);
        let mut trail = vec![(self.key(selected), self.document.items[selected].depth)];
        let mut item_i = selected;

        loop {
            let depth = self.document.items[item_i].depth;
            let parent = self.document.parents[item_i];
            let prev_sibling = self.document.previous_siblings[item_i];

            if let Some(prev) = prev_sibling.or(parent) {
                trail.push((self.key(prev), depth));
            }

            let Some(parent) = parent else {
                break;
            };

            item_i = parent;
        }

        trail
    }

    /// Where the cursor ends up after a refresh, and whether its item was
    /// lost. When lost, the cursor takes the item below the fallback that
    /// survived, keeping to the same depth unless there is none left there.
    fn follow(&self, trail: &[(Key, usize)]) -> Option<(usize, bool)> {
        let ((key, _), anchors) = trail.split_first()?;
        if let Some(item_i) = self.find_key(*key) {
            return Some((item_i, false));
        }

        anchors.iter().find_map(|&(key, depth)| {
            let anchor = self.find_key(key)?;
            let selectable = |&item_i: &usize| self.is_selectable(item_i, NavMode::IncludeSubLines);

            self.visible_from(anchor)
                .skip(1)
                .filter(|&item_i| self.document.items[item_i].depth <= depth)
                .find(selectable)
                .or(Some(anchor).filter(selectable))
                .map(|item_i| (item_i, true))
        })
    }

    pub(crate) fn resize(&mut self, w: u16, h: u16) -> Result<()> {
        self.viewport.size = (w, h);
        self.invalidate();
        self.update_cursor();
        Ok(())
    }

    fn update_cursor(&mut self) {
        // Nothing is selectable (e.g. the log of a branch with no commits).
        // Reset the cursor to a valid sentinel rather than positioning it,
        // which would index into a page with no lines and panic (#262).
        if self.is_empty() {
            self.navigation.cursor = 0;
            return;
        }

        self.clamp_scroll();
        self.clamp_cursor();
        if self.is_cursor_off_viewport() {
            self.move_cursor_to_viewport_center();
        }

        self.clamp_cursor();
        let nav_mode = self.selected_item_nav_mode();
        self.move_from_unselectable(nav_mode);
    }

    fn selected_item_nav_mode(&mut self) -> NavMode {
        if self.document.items.is_empty() {
            return NavMode::Normal;
        }

        match self.get_selected_item().data {
            ItemData::HunkLine { .. }
            | ItemData::UntrackedLine { .. }
            | ItemData::SplitLine(_)
            | ItemData::BlameCodeLine { .. } => NavMode::IncludeSubLines,
            _ => NavMode::Normal,
        }
    }

    /// Drops everything derived from `items` and `size`. The accessors below
    /// recompute what they need, when they need it.
    fn invalidate(&mut self) {
        let item_heights = self.viewport.item_heights.get_mut();
        item_heights.clear();
        item_heights.resize(self.document.items.len(), None);

        self.fit_anchor();
        self.clamp_scroll();
    }

    /// Puts the viewport back on an item that exists and is visible, after the
    /// items changed underneath it.
    fn fit_anchor(&mut self) {
        if self.document.items.is_empty() {
            self.viewport.scroll = Scroll::default();
            return;
        }

        self.viewport.scroll.item_anchor = self
            .viewport
            .scroll
            .item_anchor
            .min(self.document.items.len() - 1);

        if let Some(section) = self.hidden_by(self.viewport.scroll.item_anchor, 0) {
            self.viewport.scroll = Scroll {
                item_anchor: section,
                offset: 0,
            };
        }
    }

    /// The visible item after `item_i`, which only `item_i` itself can hide.
    fn next_visible(&self, item_i: usize) -> Option<usize> {
        let item = &self.document.items[item_i];
        let next = item_i + 1;

        if !item.data.is_section() || !self.is_collapsed(item) {
            return (next < self.document.items.len()).then_some(next);
        }

        let next = self.document.ends[item_i];
        (next < self.document.items.len()).then_some(next)
    }

    /// The visible item before `item_i`.
    fn prev_visible(&self, item_i: usize) -> Option<usize> {
        let prev = item_i.checked_sub(1)?;

        // In case prev is collapsed, we need to find the item that hides it.
        let depth = self.document.items[item_i].depth;
        Some(self.hidden_by(prev, depth).unwrap_or(prev))
    }

    /// The outermost collapsed section hiding `item_i`, looking no further out
    /// than `floor`.
    fn hidden_by(&self, item_i: usize, floor: usize) -> Option<usize> {
        let mut depth = self.document.items[item_i].depth;
        if depth <= floor {
            return None;
        }

        let mut hidden_by = None;

        for (i, ancestor) in self.document.items[..item_i].iter().enumerate().rev() {
            if ancestor.depth >= depth {
                continue;
            }

            depth = ancestor.depth;
            if ancestor.data.is_section() && self.is_collapsed(ancestor) {
                hidden_by = Some(i);
            }

            if depth <= floor {
                break;
            }
        }

        hidden_by
    }

    /// Visible items at or after `item_i`, in order.
    fn visible_from(&self, item_i: usize) -> impl Iterator<Item = usize> {
        let start = (item_i < self.document.items.len()).then_some(item_i);
        successors(start, |&item_i| self.next_visible(item_i))
    }

    /// Visible items before `item_i`, in reverse order.
    fn visible_before(&self, item_i: usize) -> impl Iterator<Item = usize> {
        successors(self.prev_visible(item_i), |&item_i| {
            self.prev_visible(item_i)
        })
    }

    /// Every visible item, from the top of the content down.
    fn visible_items(&self) -> impl Iterator<Item = usize> {
        self.visible_from(0)
    }

    /// Every visible item, from the bottom of the content up.
    fn visible_items_rev(&self) -> impl Iterator<Item = usize> {
        let last = self
            .document
            .items
            .len()
            .checked_sub(1)
            .map(|last| self.hidden_by(last, 0).unwrap_or(last));

        successors(last, |&item_i| self.prev_visible(item_i))
    }

    fn is_visible(&self, item_i: usize) -> bool {
        self.hidden_by(item_i, 0).is_none()
    }

    /// How many lines `item_i` occupies once laid out at the current width.
    fn item_height(&self, item_i: usize) -> usize {
        if let Some(height) = self.viewport.item_heights.borrow()[item_i] {
            return height as usize;
        }

        let height = self.layout.height(self, item_i);

        self.viewport.item_heights.borrow_mut()[item_i] = Some(height);
        height as usize
    }

    /// The visible items from the top of the viewport down.
    fn items_from_anchor(&self) -> impl Iterator<Item = usize> {
        self.visible_from(self.viewport.scroll.item_anchor)
    }

    fn raw_viewport_rows(&self, height: usize) -> impl Iterator<Item = (usize, usize)> {
        self.items_from_anchor()
            .scan(0, move |row, item_i| {
                let at = *row;
                let skip = if item_i == self.viewport.scroll.item_anchor
                    && self.wrap_lines
                    && !self.config.general.legacy_ui
                {
                    self.viewport.scroll.offset
                } else {
                    0
                };
                *row += self.item_height(item_i).saturating_sub(skip);
                Some((item_i, at))
            })
            .take_while(move |&(item_i, at)| {
                if self.wrap_lines && !self.config.general.legacy_ui {
                    at < height
                } else {
                    at + self.item_height(item_i) <= height
                }
            })
    }

    pub(crate) fn wrapped_offset(&self) -> usize {
        self.viewport.scroll.offset
    }

    pub(crate) fn continuation_rows(&self, height: usize) -> Vec<usize> {
        let mut rows = Vec::new();
        let viewport: Vec<_> = self.viewport_rows().collect();
        for (position, &(index, at)) in viewport.iter().enumerate() {
            if !matches!(
                self.document.items[index].data,
                ItemData::HunkLine { .. } | ItemData::UntrackedLine { .. }
            ) {
                continue;
            }
            let skip = if index == self.viewport.scroll.item_anchor {
                self.viewport.scroll.offset
            } else {
                0
            };
            let start = if skip == 0 { 1 } else { 0 };
            for row in start
                ..self.item_height(index).saturating_sub(skip).min(
                    viewport
                        .get(position + 1)
                        .map_or(height, |&(_, row)| row)
                        .saturating_sub(at),
                )
            {
                if at + row < height {
                    rows.push(at + row);
                }
            }
        }
        rows
    }

    /// Paint after wrapping so the closing bracket follows the final visual row.
    pub(crate) fn wrapped_block_gutters(&self, height: usize) -> Vec<(usize, &'static str)> {
        let ItemData::ChangeBlock {
            diff,
            file_i,
            block,
        } = &self.get_selected_item().data
        else {
            return vec![];
        };
        let mut rows = Vec::new();
        let viewport: Vec<_> = self.viewport_rows().collect();
        for (position, &(index, at)) in viewport.iter().enumerate() {
            let ItemData::HunkLine {
                diff: source,
                file_i: file,
                hunk_i,
                line_i,
                ..
            } = &self.document.items[index].data
            else {
                continue;
            };
            if !std::rc::Rc::ptr_eq(source, diff)
                || file != file_i
                || *hunk_i != block.hunk
                || !block.lines.contains(line_i)
            {
                continue;
            }
            let skip = if index == self.viewport.scroll.item_anchor {
                self.viewport.scroll.offset
            } else {
                0
            };
            let total = self.item_height(index).saturating_sub(skip);
            let visible = total.min(
                viewport
                    .get(position + 1)
                    .map_or(height, |&(_, row)| row)
                    .saturating_sub(at),
            );
            for row in 0..visible {
                if at + row >= height {
                    break;
                }
                let glyph = if *line_i + 1 == block.lines.end && row + 1 == total {
                    "╰"
                } else {
                    "│"
                };
                rows.push((at + row, glyph));
            }
        }
        rows
    }

    /// The item drawn at `row` of the viewport, if the content reaches it.
    fn item_at_row(&self, row: usize) -> Option<usize> {
        self.viewport_rows()
            .take_while(|&(_, at)| at <= row)
            .last()
            .filter(|&(item_i, at)| row < at + self.item_height(item_i))
            .map(|(item_i, _)| item_i)
    }

    /// Moves the top of the viewport `lines` further down the content, coming
    /// to rest on the last line there is.
    fn advance(&mut self, mut lines: usize) {
        if self.document.items.is_empty() {
            return;
        }

        while lines > 0 {
            let height = self.item_height(self.viewport.scroll.item_anchor);
            let left = height.saturating_sub(self.viewport.scroll.offset);

            if lines < left {
                self.viewport.scroll.offset += lines;
                return;
            }

            let Some(next) = self.next_visible(self.viewport.scroll.item_anchor) else {
                self.viewport.scroll.offset = height.saturating_sub(1);
                return;
            };

            lines -= left;
            self.viewport.scroll = Scroll {
                item_anchor: next,
                offset: 0,
            };
        }
    }

    /// Moves the top of the viewport `lines` back up the content, coming to
    /// rest at the top of it.
    fn retreat(&mut self, lines: usize) {
        self.viewport.scroll = self.retreated(self.viewport.scroll, lines);
    }

    /// `scroll` taken `lines` back up the content, coming to rest at the top
    /// of it.
    fn retreated(&self, mut scroll: Scroll, mut lines: usize) -> Scroll {
        if lines <= scroll.offset {
            scroll.offset -= lines;
            return scroll;
        }

        lines -= scroll.offset;
        scroll.offset = 0;

        while lines > 0 {
            let Some(prev) = self.prev_visible(scroll.item_anchor) else {
                break;
            };

            let height = self.item_height(prev);
            scroll = Scroll {
                item_anchor: prev,
                offset: height.saturating_sub(lines),
            };

            if lines <= height {
                break;
            }

            lines -= height;
        }

        scroll
    }

    /// Lines of content from the top of the viewport down, counting no further
    /// than `limit` so that nothing below the viewport is laid out.
    fn lines_below_anchor(&self, limit: usize) -> usize {
        if self.document.items.is_empty() {
            return 0;
        }

        let mut lines = self
            .item_height(self.viewport.scroll.item_anchor)
            .saturating_sub(self.viewport.scroll.offset);

        for item_i in self.items_from_anchor().skip(1) {
            if lines >= limit {
                break;
            }

            lines += self.item_height(item_i);
        }

        lines
    }

    /// Lines of content above the top of the viewport, counting no further
    /// than `limit`.
    fn lines_above_anchor(&self, limit: usize) -> usize {
        let mut lines = self.viewport.scroll.offset;
        let mut item_i = self.viewport.scroll.item_anchor;

        while lines < limit {
            let Some(prev) = self.prev_visible(item_i) else {
                break;
            };

            lines += self.item_height(prev);
            item_i = prev;
        }

        lines.min(limit)
    }

    /// Whether the page renders no lines at all, e.g. the log of a branch
    /// with no commits.
    fn is_empty(&self) -> bool {
        !self
            .visible_items()
            .any(|item_i| self.item_height(item_i) > 0)
    }

    fn is_cursor_off_viewport(&self) -> bool {
        !self
            .item_views()
            .any(|item| item.highlighted || item.item_index == self.navigation.cursor)
    }

    fn move_cursor_to_viewport_center(&mut self) {
        let half_viewport = self.viewport.size.1 as usize / 2;

        // Scrolling is allowed to run past the content, so the middle of the
        // page may hold no item at all. Fall back to the last one drawn.
        let center = self
            .item_at_row(half_viewport)
            .or_else(|| self.viewport_rows().last().map(|(item_i, _)| item_i));

        if let Some(item_i) = center {
            self.navigation.cursor = item_i;
        }
    }

    fn clamp_cursor(&mut self) {
        self.navigation.cursor = self
            .navigation
            .cursor
            .clamp(0, self.document.items.len().saturating_sub(1));
    }

    /// Pulls the viewport back up if it has scrolled further than the content
    /// allows.
    fn clamp_scroll(&mut self) {
        let wanted = (self.viewport.size.1 as usize).saturating_sub(BOTTOM_CONTEXT_LINES);
        let below = self.lines_below_anchor(wanted);
        if below >= wanted {
            return;
        }

        let over = wanted - below;
        let above = self.lines_above_anchor(over + BOTTOM_CONTEXT_LINES);
        self.retreat(over.min(above.saturating_sub(BOTTOM_CONTEXT_LINES)));
    }

    fn move_from_unselectable(&mut self, nav_mode: NavMode) {
        if !self.is_selectable(self.navigation.cursor, nav_mode) {
            self.select_previous(nav_mode);
        }
        if !self.is_selectable(self.navigation.cursor, nav_mode) {
            self.select_next(nav_mode);
        }
    }

    pub(crate) fn move_cursor_to_viewport_line(&mut self, viewport_line: usize) {
        let Some(new_cursor) = self.item_at_row(viewport_line) else {
            return;
        };
        // A refresh can invalidate selection while retaining this row as its
        // fallback. Clicking it is an explicit new selection, even at the same index.
        if self.navigation.cursor == new_cursor && !self.navigation.gap {
            return;
        }

        let old_cursor = self.navigation.cursor;
        let old_gap = self.navigation.gap;
        self.navigation.cursor = new_cursor;
        self.navigation.gap = false;

        let nav_mode = self.selected_item_nav_mode();
        self.move_from_unselectable(nav_mode);

        if !self.is_selectable(self.navigation.cursor, nav_mode) {
            // There was no selectable item; keep the previous selection validity.
            self.navigation.cursor = old_cursor;
            self.navigation.gap = old_gap;
        } else {
            self.navigation.gap_reason = None;
            // A clicked continuation is already visible; don't jump back to
            // the start of its logical line.
            if !(self.wrap_lines
                && self.navigation.cursor == self.viewport.scroll.item_anchor
                && self.viewport.scroll.offset > 0)
            {
                self.scroll_fit_start();
            }
        }
    }

    pub(crate) fn move_cursor_to_top(&mut self) {
        if let Some(first) = self.find_item(|item| !item.unselectable) {
            self.navigation.cursor = first;
            self.navigation.gap = false;
            self.viewport.scroll = Scroll::default();
        }
    }

    pub(crate) fn move_cursor_to_bottom(&mut self) {
        if let Some(last) = self.rfind_item(|item| !item.unselectable) {
            self.navigation.cursor = last;
            self.navigation.gap = false;
            self.scroll_fit_end();
        }
    }

    pub(crate) fn is_collapsed(&self, item: &Item) -> bool {
        self.folding
            .is_collapsed(item, self.content.has_default_file_folds())
    }

    pub(crate) fn get_selected_item(&self) -> &Item {
        if self.navigation.gap {
            return &self.navigation.nothing;
        }

        let item = self
            .document
            .items
            .get(self.navigation.cursor)
            .unwrap_or(&self.navigation.nothing);
        if let ItemData::SplitLine(row) = &item.data {
            row.target(self.split_new)
                .unwrap_or(&self.navigation.nothing)
        } else {
            item
        }
    }

    pub(crate) fn select_matching<F: Fn(&ItemData) -> bool>(&mut self, predicate: F) -> bool {
        let Some(item_i) = self.find_item(|item| !item.unselectable && (predicate(&item.data) || matches!(&item.data, ItemData::SplitLine(row) if [row.old.as_deref(), row.new.as_deref()].into_iter().flatten().any(|source| predicate(&source.data)))))
        else {
            return false;
        };

        if let ItemData::SplitLine(row) = &self.document.items[item_i].data {
            self.split_new = row.new.as_deref().is_some_and(|item| predicate(&item.data));
        }
        self.navigation.cursor = item_i;
        self.navigation.gap = false;
        self.center_on_cursor();
        self.scroll_fit_end();
        self.scroll_fit_start();

        true
    }

    pub(crate) fn select_last_matching<F: Fn(&ItemData) -> bool>(&mut self, predicate: F) -> bool {
        let Some(item_i) = self.rfind_item(|item| !item.unselectable && predicate(&item.data))
        else {
            return false;
        };

        self.navigation.cursor = item_i;
        self.navigation.gap = false;
        self.center_on_cursor();
        self.scroll_fit_start();

        true
    }

    /// Draws the cursor halfway down the page, or as near to it as the
    /// content above reaches.
    fn center_on_cursor(&mut self) {
        self.viewport.scroll = Scroll {
            item_anchor: self.navigation.cursor,
            offset: 0,
        };

        self.retreat(self.viewport.size.1 as usize / 2);
        self.clamp_scroll();
    }

    /// Moves the cursor to the nearest item whose text `query` matches, looking
    /// in `direction` and wrapping around the ends. `query` is a regex, matched
    /// ignoring case unless it has uppercase in it.
    pub(crate) fn search(&mut self, query: &str, direction: SearchDirection) -> Result<()> {
        debug_assert!(!query.is_empty());

        let matcher = matcher(query)?;
        let found = self.move_to_match(&matcher, direction);

        // Remembered even when nothing matched, so that `n` retries it.
        self.search = Some(Search {
            query: query.to_string(),
            matcher,
            direction,
        });

        if found {
            Ok(())
        } else {
            Err(Error::NoSearchMatch(query.to_string()))
        }
    }

    /// Repeats the last search. `reverse` flips its direction, as `N` does in vim.
    pub(crate) fn search_repeat(&mut self, reverse: bool) -> Result<()> {
        let Some(search) = &self.search else {
            return Err(Error::NoPreviousSearch);
        };

        let query = search.query.clone();
        let matcher = search.matcher.clone();
        let direction = if reverse {
            search.direction.reverse()
        } else {
            search.direction
        };

        if self.move_to_match(&matcher, direction) {
            Ok(())
        } else {
            Err(Error::NoSearchMatch(query))
        }
    }

    /// Whether a match was found, in which case the cursor is on it.
    fn move_to_match(&mut self, matcher: &Regex, direction: SearchDirection) -> bool {
        let Some(item_i) = self.find_match(matcher, direction) else {
            return false;
        };

        if let ItemData::SplitLine(row) = &self.document.items[item_i].data {
            self.split_new = row.new.as_deref().is_some_and(|item| {
                if let ItemData::HunkLine {
                    diff,
                    file_i,
                    hunk_i,
                    line_range,
                    ..
                } = &item.data
                {
                    matcher.is_match(&diff.hunk_content(*file_i, *hunk_i)[line_range.clone()])
                } else {
                    false
                }
            });
        }
        self.reveal(item_i);
        self.navigation.cursor = item_i;
        self.navigation.gap = false;
        self.scroll_to_cursor();
        true
    }

    fn reveal(&mut self, item_i: usize) {
        while let Some(section) = self.hidden_by(item_i, 0) {
            self.folding
                .set_override(self.document.items[section].id, false);

            // Only the opened section's own height changes, by losing its `…`.
            self.viewport.item_heights.get_mut()[section] = None;
        }

        self.clamp_scroll();
    }

    /// The nearest match from the cursor, wrapping around the ends.
    fn find_match(&self, matcher: &Regex, direction: SearchDirection) -> Option<usize> {
        self.navigation
            .find_match(self.document.items.len(), direction, |item| {
                self.item_matches(item, matcher)
            })
    }

    fn item_matches(&self, item_i: usize, matcher: &Regex) -> bool {
        // A bare query follows the rendered tree names: matching hidden parent
        // paths would stop n/N on rows with no visible match. Queries containing
        // a separator explicitly opt into repository-relative path matching.
        let path_match = matcher.as_str().contains('/')
            && match &self.document.items[item_i].data {
                ItemData::LazyFile { key, .. } => {
                    matcher.is_match(&crate::utils::display::display_path(&key.path))
                }
                ItemData::Untracked(path)
                | ItemData::DetailFile { path, .. }
                | ItemData::Directory { path, .. }
                | ItemData::ChangesDirectory { path, .. }
                | ItemData::ReviewDirectory { path }
                | ItemData::UntrackedDirectory { path, .. } => {
                    matcher.is_match(&crate::utils::display::display_path(path))
                }
                ItemData::Delta { diff, file_i, .. } => {
                    let header = &diff.file_diffs[*file_i].header;
                    [
                        header.old_file.fmt(&diff.text),
                        header.new_file.fmt(&diff.text),
                    ]
                    .iter()
                    .any(|path| path.as_ref() != "/dev/null" && matcher.is_match(path))
                }
                _ => false,
            };
        if path_match {
            return true;
        }

        // Source coordinates are presentation metadata, not searchable code.
        if let ItemData::HunkLine {
            diff,
            file_i,
            hunk_i,
            line_range,
            ..
        } = &self.document.items[item_i].data
        {
            return matcher.is_match(&diff.hunk_content(*file_i, *hunk_i)[line_range.clone()]);
        }
        if let ItemData::SplitLine(row) = &self.document.items[item_i].data {
            return [row.old.as_deref(), row.new.as_deref()].into_iter().flatten().any(|item| {
                matches!(&item.data, ItemData::HunkLine { diff, file_i, hunk_i, line_range, .. } if matcher.is_match(&diff.hunk_content(*file_i, *hunk_i)[line_range.clone()]))
            });
        }
        self.layout.matches(self, item_i, matcher)
    }

    pub(crate) fn clear_search(&mut self) {
        self.search = None;
    }

    pub(crate) fn get_search_matcher(&self) -> Option<&Regex> {
        self.search.as_ref().map(|search| &search.matcher)
    }

    fn scroll_to_cursor(&mut self) {
        if self.is_cursor_off_viewport() {
            self.center_on_cursor();
        }

        self.scroll_fit_end();
        self.scroll_fit_start();
    }

    fn find_item<P: Fn(&Item) -> bool>(&self, predicate: P) -> Option<usize> {
        self.visible_items()
            .find(|&item_i| predicate(&self.document.items[item_i]))
    }

    fn rfind_item<P: Fn(&Item) -> bool>(&self, predicate: P) -> Option<usize> {
        self.visible_items_rev()
            .find(|&item_i| predicate(&self.document.items[item_i]))
    }

    pub(crate) fn is_valid_viewport_line(&self, viewport_line: usize) -> bool {
        let Some(target_item_i) = self.item_at_row(viewport_line) else {
            return false;
        };
        self.nav_filter(target_item_i, NavMode::IncludeSubLines)
    }

    /// Whether `item_i` is the cursor or sits within the subtree it heads, and
    /// so draws highlighted.
    fn is_selected(&self, item_i: usize) -> bool {
        let Some(depth) = self
            .document
            .items
            .get(self.navigation.cursor)
            .map(|item| item.depth)
        else {
            return false;
        };

        if self.navigation.gap {
            return false;
        }

        let _ = depth;
        item_i >= self.navigation.cursor && item_i < self.document.ends[self.navigation.cursor]
    }

    pub(crate) fn item_views(&self) -> impl Iterator<Item = ItemView> {
        let cursor_depth = self
            .document
            .items
            .get(self.navigation.cursor)
            .map(|item| item.depth);

        // The cursor may be above the viewport with the subtree it highlights
        // reaching into it, so the first item on page has to say for itself
        // whether it is selected. The rest follow from it.
        self.viewport_rows().scan(
            self.is_selected(self.viewport.scroll.item_anchor),
            move |highlighted, (item_index, _)| {
                if item_index == self.viewport.scroll.item_anchor {
                    *highlighted = self.is_selected(item_index);
                }
                if item_index == self.navigation.cursor {
                    *highlighted = !self.navigation.gap;
                } else if cursor_depth
                    .is_some_and(|depth| self.document.items[item_index].depth <= depth)
                {
                    *highlighted = false;
                }

                Some(ItemView {
                    item_index,
                    highlighted: *highlighted,
                })
            },
        )
    }
}

pub(crate) struct ItemView {
    pub(crate) item_index: usize,
    pub(crate) highlighted: bool,
}

impl PageViewModel {
    pub(crate) fn select_target(&mut self, file: &str, line_num: u32) {
        if self.select_matching(|data| {
            matches!(data, ItemData::Delta { diff, file_i, .. }
            if diff.file_diffs[*file_i].header.new_file.fmt(&diff.text) == file)
        }) {
            self.set_fold(false);
        }
        let found = self.select_matching(|data| {
            if let ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                line_range,
                ..
            } = data
            {
                if diff.file_diffs[*file_i].header.new_file.fmt(&diff.text) != file {
                    return false;
                }
                let line = &diff.hunk_content(*file_i, *hunk_i)[line_range.clone()];
                !line.starts_with('-')
                    && diff.hunk_line_new_file_num(*file_i, *hunk_i, *line_i) == line_num
            } else {
                false
            }
        });
        if !found {
            self.select_matching(|data| {
                matches!(data, ItemData::Delta { diff, file_i, .. }
                    if diff.file_diffs[*file_i].header.new_file.fmt(&diff.text) == file)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, DocumentLayout, Item, ItemData, PageViewModel, Regex, SelectionChange};
    use crate::config::init_test_config;
    use crate::view_model::document::item::SectionHeader;

    #[test]
    fn injected_layout_drives_measurement_search_and_resize_invalidation() {
        use std::{cell::Cell, rc::Rc};
        struct Layout(Rc<Cell<usize>>);
        impl DocumentLayout for Layout {
            fn height(&self, page: &PageViewModel, _: usize) -> u16 {
                self.0.set(self.0.get() + 1);
                if page.size().0 < 40 { 3 } else { 2 }
            }

            fn matches(&self, _: &PageViewModel, item: usize, matcher: &Regex) -> bool {
                item == 1 && matcher.is_match("rendered label")
            }
        }
        let calls = Rc::new(Cell::new(0));
        let mut page = PageViewModel::new(
            Rc::new(Layout(calls.clone())),
            Arc::new(init_test_config().unwrap()),
            (80, 12),
            Box::new(|| {
                Ok((0..3)
                    .map(|id| Item {
                        id,
                        data: ItemData::Raw("source".into()),
                        ..Default::default()
                    })
                    .collect())
            }),
        )
        .unwrap();
        page.viewport.item_heights.borrow_mut().fill(None);
        calls.set(0);
        assert_eq!(page.item_height(0), 2);
        assert_eq!(page.item_height(0), 2);
        assert_eq!(calls.get(), 1, "only demanded measurements are cached");
        page.resize(20, 12).unwrap();
        assert_eq!(page.item_height(0), 3);
        assert!(page.item_matches(1, &Regex::new("rendered").unwrap()));
        assert!(!page.item_matches(0, &Regex::new("rendered").unwrap()));
    }

    fn page_of(item_count: usize, size: (u16, u16)) -> PageViewModel {
        let config = Arc::new(init_test_config().unwrap());

        PageViewModel::new(
            std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
            config,
            size,
            Box::new(move || {
                Ok((0..item_count)
                    .map(|i| Item {
                        id: i as u64,
                        data: ItemData::Raw(format!("item {i}")),
                        ..Default::default()
                    })
                    .collect())
            }),
        )
        .unwrap()
    }

    /// A page of `(depth, is_section)` items, so that collapsing can be
    /// exercised without building a whole diff.
    fn tree_page(spec: &[(usize, bool)], size: (u16, u16)) -> PageViewModel {
        let config = Arc::new(init_test_config().unwrap());
        let spec = spec.to_vec();

        PageViewModel::new(
            std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
            config,
            size,
            Box::new(move || {
                Ok(spec
                    .iter()
                    .enumerate()
                    .map(|(i, &(depth, is_section))| Item {
                        id: i as u64,
                        depth,
                        data: if is_section {
                            ItemData::Header(SectionHeader::Tags)
                        } else {
                            ItemData::Raw(format!("item {i}"))
                        },
                        ..Default::default()
                    })
                    .collect())
            }),
        )
        .unwrap()
    }

    /// section 0
    ///   leaf 1
    ///   section 2
    ///     leaf 3
    ///     leaf 4
    ///   leaf 5
    /// section 6
    ///   leaf 7
    const TREE: &[(usize, bool)] = &[
        (0, true),
        (1, false),
        (1, true),
        (2, false),
        (2, false),
        (1, false),
        (0, true),
        (1, false),
    ];

    #[test]
    fn clicking_the_same_row_reselects_an_invalidated_section() {
        let mut page = tree_page(TREE, (80, 20));
        page.navigation.cursor = 2;
        let row = page
            .viewport_rows()
            .find(|&(index, _)| index == 2)
            .unwrap()
            .1;
        let collapsed = page.is_collapsed(&page.document.items[2]);
        page.navigation.gap = true;
        page.navigation.gap_reason = Some(SelectionChange::File);
        page.move_cursor_to_viewport_line(row);
        assert!(!page.navigation.gap);
        assert!(page.navigation.gap_reason.is_none());
        assert_eq!(page.get_selected_item().id, 2);
        page.toggle_section().unwrap();
        assert_ne!(page.is_collapsed(page.get_selected_item()), collapsed);
    }

    fn visible(page: &PageViewModel) -> (Vec<usize>, Vec<usize>) {
        let down = page.visible_items().collect::<Vec<_>>();
        let mut up = page.visible_items_rev().collect::<Vec<_>>();
        up.reverse();
        (down, up)
    }

    /// Walking up is as lazy as walking down, and has to reach the same items.
    #[test]
    fn walks_the_tree_both_ways() {
        let mut page = tree_page(TREE, (80, 20));
        assert_eq!(visible(&page), ((0..8).collect(), (0..8).collect()));

        // An inner section shuts, and is stepped over from either side.
        page.folding.extend_defaults([2]);
        assert_eq!(
            visible(&page),
            (vec![0, 1, 2, 5, 6, 7], vec![0, 1, 2, 5, 6, 7])
        );
        assert_eq!(Some(2), page.prev_visible(5));
        assert_eq!(Some(5), page.next_visible(2));
        assert!(!page.is_visible(3));

        // Its outer section shuts over it: the outermost stands in for both.
        page.folding.extend_defaults([0]);
        assert_eq!(visible(&page), (vec![0, 6, 7], vec![0, 6, 7]));
        assert_eq!(Some(0), page.prev_visible(6));
        assert_eq!(Some(6), page.next_visible(0));
        assert!(!page.is_visible(2));
    }

    /// Scrolling down over a collapsed section and back up again lands where
    /// it started.
    #[test]
    fn scrolls_back_over_a_collapsed_section() {
        let mut page = tree_page(TREE, (80, 4));
        page.folding.extend_defaults([2]);

        page.scroll_view_down(3);
        assert_eq!(5, page.viewport.scroll.item_anchor);

        page.scroll_view_up(3);
        assert_eq!(0, page.viewport.scroll.item_anchor);
        assert_eq!(0, page.viewport.scroll.offset);
    }

    fn laid_out_count(page: &PageViewModel) -> usize {
        page.viewport
            .item_heights
            .borrow()
            .iter()
            .filter(|height| height.is_some())
            .count()
    }

    /// Items are laid out on demand, so a long list costs no more than a short
    /// one until something actually scrolls down to it.
    #[test]
    fn only_lays_out_what_it_reaches() {
        let mut page = page_of(10_000, (80, 20));
        assert!(laid_out_count(&page) < 50, "{}", laid_out_count(&page));

        page.scroll_view_down(100);
        assert!(laid_out_count(&page) < 150, "{}", laid_out_count(&page));
    }

    /// The viewport is anchored to an item, so jumping to the bottom lays out
    /// what it lands on rather than everything it skipped over.
    #[test]
    fn jumping_to_the_bottom_skips_the_middle() {
        let mut page = page_of(10_000, (80, 20));

        page.move_cursor_to_bottom();

        assert_eq!(9_999, page.navigation.cursor);
        assert!(laid_out_count(&page) < 50, "{}", laid_out_count(&page));
    }

    /// Scrolling is allowed a couple of lines past the content, so on a page
    /// the content doesn't fill, its center lands past the last line.
    #[test]
    fn recenter_cursor_in_a_viewport_the_content_doesnt_fill() {
        let mut page = page_of(3, (80, 20));

        page.scroll_view_down(2);
        page.resize(80, 20).unwrap();

        assert_eq!(2, page.navigation.cursor);
    }
}

#[cfg(test)]
mod incremental_tests {
    use super::{Arc, DocumentLayout, Item, ItemData, PageViewModel, Regex, StatusGroup};
    use std::{collections::HashMap, sync::Mutex};
    struct Measured(Arc<Mutex<HashMap<u64, usize>>>);
    impl DocumentLayout for Measured {
        fn height(&self, page: &PageViewModel, index: usize) -> u16 {
            *self
                .0
                .lock()
                .unwrap()
                .entry(page.document()[index].id)
                .or_default() += 1;
            1
        }

        fn matches(&self, _: &PageViewModel, _: usize, _: &Regex) -> bool {
            false
        }
    }
    #[test]
    fn subtree_install_keeps_unrelated_measurements_and_indexed_selection() {
        let counts = Arc::new(Mutex::new(HashMap::new()));
        let mut items = vec![Item {
            id: StatusGroup::Changes.id(),
            data: ItemData::GroupTitle {
                name: "Changes",
                count: Some(1000),
            },
            ..Item::default()
        }];
        items.extend((1..=1000).map(|id| Item {
            id,
            depth: 1,
            data: ItemData::Raw(format!("file-{id}")),
            ..Item::default()
        }));
        let mut page = PageViewModel::new(
            std::rc::Rc::new(Measured(counts.clone())),
            Arc::new(crate::config::init_test_config().unwrap()),
            (80, 8),
            Box::new(move || Ok(items.clone())),
        )
        .unwrap();
        page.item_height(999);
        let before = counts.lock().unwrap()[&999];
        page.replace_background_subtrees(vec![crate::view_model::document::SubtreePatch {
            root: 1,
            items: vec![
                Item {
                    id: 1,
                    depth: 1,
                    data: ItemData::Raw("file-1".into()),
                    ..Item::default()
                },
                Item {
                    id: 10001,
                    depth: 2,
                    data: ItemData::Raw("new diff line".into()),
                    ..Item::default()
                },
            ],
        }]);
        let relocated = page.document.index(999).unwrap();
        assert_eq!(relocated, 1000);
        page.item_height(relocated);
        assert_eq!(
            counts.lock().unwrap()[&999],
            before,
            "unchanged rows were remeasured"
        );
        assert_eq!(page.document.parents[2], Some(1));
        assert_eq!(page.document.find_key((999, 0)), Some(relocated));
    }
}

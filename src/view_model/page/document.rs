//! Indexed materialized document. Repository queries never mutate it directly.
use super::{Item, Key};
use std::collections::HashMap;
#[derive(Default)]
pub(super) struct Document {
    pub items: Vec<Item>,
    pub top_level_sections: Vec<usize>,
    pub headings: HashMap<u64, usize>,
    keys: Vec<Key>,
    positions: HashMap<Key, usize>,
    pub parents: Vec<Option<usize>>,
    pub previous_siblings: Vec<Option<usize>>,
    pub ends: Vec<usize>,
}
impl Document {
    pub fn reindex(&mut self) {
        self.top_level_sections.clear();
        self.headings.clear();
        self.keys.clear();
        self.positions.clear();
        self.parents.clear();
        self.previous_siblings.clear();
        self.ends = vec![self.items.len(); self.items.len()];
        let mut counts = HashMap::<u64, usize>::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut siblings = HashMap::new();
        for (i, item) in self.items.iter().enumerate() {
            while stack
                .last()
                .is_some_and(|&at| self.items[at].depth >= item.depth)
            {
                let at = stack.pop().unwrap();
                self.ends[at] = i;
            }
            let parent = stack.last().copied();
            self.parents.push(parent);
            self.previous_siblings
                .push(siblings.get(&(parent, item.depth)).copied());
            if !item.unselectable {
                siblings.insert((parent, item.depth), i);
            }
            stack.push(i);
            let nth = counts.entry(item.id).or_default();
            let key = (item.id, *nth);
            *nth += 1;
            self.keys.push(key);
            self.positions.insert(key, i);
            if item.depth == 0 && item.data.is_section() {
                self.top_level_sections.push(i);
                self.headings.insert(item.id, i);
            }
        }
    }

    /// Replace one range. Return whether callers must rebuild indexes after
    /// their batch; metadata-only updates preserve every indexed relationship.
    pub fn replace_range(&mut self, range: std::ops::Range<usize>, items: Vec<Item>) -> bool {
        let same_topology = range.len() == items.len()
            && self.items[range.clone()]
                .iter()
                .zip(&items)
                .all(|(old, new)| {
                    old.id == new.id
                        && old.depth == new.depth
                        && old.unselectable == new.unselectable
                        && old.data.is_section() == new.data.is_section()
                });
        if same_topology {
            for (target, next) in self.items[range].iter_mut().zip(items) {
                *target = next;
            }
        } else {
            self.items.splice(range, items);
        }
        !same_topology
    }

    /// The root containing this row, using indexed parent/subtree boundaries.
    pub fn root_range(&self, index: usize) -> std::ops::Range<usize> {
        if self.items.is_empty() {
            return 0..0;
        }
        let mut start = index.min(self.items.len() - 1);
        while let Some(parent) = self.parents[start] {
            start = parent;
        }
        start..self.ends[start]
    }

    pub fn key(&self, i: usize) -> Key {
        self.keys[i]
    }

    pub fn find_key(&self, key: Key) -> Option<usize> {
        self.positions.get(&key).copied()
    }

    pub fn index(&self, id: u64) -> Option<usize> {
        self.find_key((id, 0))
    }
}

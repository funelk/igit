//! View geometry and cached measurements, independent of repository capabilities.
use super::Scroll;
use std::cell::RefCell;
pub(super) struct Viewport {
    pub size: (u16, u16),
    pub scroll: Scroll,
    pub item_heights: RefCell<Vec<Option<u16>>>,
}
impl Viewport {
    pub fn replace_measurements(&mut self, range: std::ops::Range<usize>, count: usize) {
        self.item_heights
            .get_mut()
            .splice(range, std::iter::repeat_n(None, count));
    }

    pub fn new(size: (u16, u16)) -> Self {
        Self {
            size,
            scroll: Scroll::default(),
            item_heights: RefCell::new(Vec::new()),
        }
    }
}

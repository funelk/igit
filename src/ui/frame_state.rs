//! Renderer-owned measurements, hit maps and terminal frame cache.
//! UI may populate fields; input consumers only inspect them or request transitions.
use crate::{
    Result,
    ops::command::Op,
    ui::term::{FrameBuffer, TermBackend},
};
use crossterm::event::{KeyCode, KeyModifiers};
#[derive(Default)]
pub(crate) struct WorkflowPanelState {
    pub(super) scroll: usize,
    pub(super) max_scroll: usize,
    pub(super) visible_rows: usize,
    pub(super) width: u16,
    pub(super) anchor: Option<usize>,
    pub(super) details: bool,
    pub(super) target_overflow: bool,
    pub(super) hits: Vec<(u16, u16, u16, Op)>,
}
impl WorkflowPanelState {
    pub(crate) fn scroll_by(&mut self, delta: isize) {
        self.scroll = self
            .scroll
            .saturating_add_signed(delta)
            .min(self.max_scroll);
        self.anchor = None;
    }

    pub(crate) fn scroll(&self) -> usize {
        self.scroll
    }

    pub(crate) fn max_scroll(&self) -> usize {
        self.max_scroll
    }

    pub(crate) fn visible_rows(&self) -> usize {
        self.visible_rows
    }

    pub(crate) fn details(&self) -> bool {
        self.details
    }

    pub(crate) fn target_overflow(&self) -> bool {
        self.target_overflow
    }

    pub(crate) fn hits(&self) -> &[(u16, u16, u16, Op)] {
        &self.hits
    }

    pub(crate) fn toggle_details(&mut self) {
        self.details = !self.details;
        self.scroll = 0;
        self.anchor = None;
    }
}
#[derive(Default)]
pub(crate) struct FrameState {
    interaction_revision: (u64, u64),
    pub(super) footer_hits: Vec<(u16, u16, Op)>,
    pub(super) footer_row: Option<u16>,
    pub(super) footer_key_hits: Vec<(u16, u16, KeyModifiers, KeyCode)>,
    pub(super) previous_frame: Option<FrameBuffer>,
    pub(super) key_hint_page: usize,
    pub(super) key_hint_pages: usize,
    pub(super) key_hint_hits: Vec<(u16, u16, u16, KeyModifiers, KeyCode)>,
    pub(super) key_hint_bounds: Option<(u16, u16, u16, u16)>,
    pub(super) workflow_panel: WorkflowPanelState,
}
impl FrameState {
    pub(super) fn synchronize(&mut self, state: &crate::view_model::TuiViewModel) {
        let revision = state.interaction_revision();
        if self.interaction_revision.0 != revision.0 {
            self.reset_workflow();
        }
        if self.interaction_revision.1 != revision.1 {
            self.reset_prefix_page();
        }
        self.interaction_revision = revision;
    }

    pub(crate) fn footer_hits(&self) -> &[(u16, u16, Op)] {
        &self.footer_hits
    }

    pub(crate) fn footer_row(&self) -> Option<u16> {
        self.footer_row
    }

    pub(crate) fn footer_key_hits(&self) -> &[(u16, u16, KeyModifiers, KeyCode)] {
        &self.footer_key_hits
    }

    pub(crate) fn previous_frame(&self) -> &Option<FrameBuffer> {
        &self.previous_frame
    }

    pub(crate) fn key_hint_page(&self) -> usize {
        self.key_hint_page
    }

    pub(crate) fn key_hint_pages(&self) -> usize {
        self.key_hint_pages.max(1)
    }

    pub(crate) fn key_hint_hits(&self) -> &[(u16, u16, u16, KeyModifiers, KeyCode)] {
        &self.key_hint_hits
    }

    pub(crate) fn key_hint_bounds(&self) -> Option<(u16, u16, u16, u16)> {
        self.key_hint_bounds
    }

    pub(crate) fn workflow_panel(&self) -> &WorkflowPanelState {
        &self.workflow_panel
    }

    pub(crate) fn invalidate(&mut self) {
        self.previous_frame = None;
    }

    pub(crate) fn reset_prefix_page(&mut self) {
        self.key_hint_page = 0;
    }

    pub(crate) fn page_prefix(&mut self, delta: isize) {
        self.key_hint_page = (self.key_hint_page as isize + delta)
            .rem_euclid(self.key_hint_pages() as isize) as usize;
    }

    pub(crate) fn reset_workflow(&mut self) {
        self.workflow_panel = WorkflowPanelState::default();
    }

    pub(crate) fn scroll_workflow(&mut self, delta: isize) {
        self.workflow_panel.scroll_by(delta);
    }

    pub(crate) fn toggle_workflow_details(&mut self) {
        self.workflow_panel.toggle_details();
    }

    pub(super) fn present(&mut self, term: &mut TermBackend, frame: FrameBuffer) -> Result<()> {
        term.present(frame, &mut self.previous_frame)
    }
}

#[cfg(test)]
mod tests {
    use super::FrameState;
    #[test]
    fn prefix_paging_wraps_in_both_directions_and_handles_no_layout() {
        let mut frame = FrameState::default();
        frame.page_prefix(-1);
        assert_eq!(frame.key_hint_page(), 0);
        frame.key_hint_pages = 3;
        frame.page_prefix(-1);
        assert_eq!(frame.key_hint_page(), 2);
        frame.page_prefix(1);
        assert_eq!(frame.key_hint_page(), 0);
        frame.page_prefix(1);
        assert_eq!(frame.key_hint_page(), 1);
    }
}

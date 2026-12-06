//! Terminal adapter owns frame resources; the presentation model contains no renderer state.
use super::{FrameState, term::Term};
use crate::{
    Result,
    view_model::{TuiViewModel, commands::CommandPresentation},
};

#[derive(Default)]
pub(crate) struct Tui {
    frame: FrameState,
}
impl Tui {
    #[cfg(test)]
    pub(crate) fn frame(&self) -> &FrameState {
        &self.frame
    }

    pub(crate) fn invalidate(&mut self) {
        self.frame.invalidate();
    }

    pub(crate) fn handle_event(
        &mut self,
        term: &Term,
        state: &mut TuiViewModel,
        event: crossterm::event::Event,
    ) -> Result<Vec<super::input::InputCommand>> {
        if state.pages().is_empty() {
            return Ok(Vec::new());
        }
        self.frame.synchronize(state);
        let height = if state.help_open() {
            term.size()
                .map_or(state.page().size().1, |(_, height)| height)
        } else {
            state.page().size().1
        };
        super::input::Input::new(state, &mut self.frame, height).process(event)
    }

    pub(crate) fn draw(
        &mut self,
        term: &mut Term,
        state: &mut TuiViewModel,
        project: impl FnOnce(&TuiViewModel) -> CommandPresentation,
    ) -> Result<()> {
        self.frame.synchronize(state);
        let layout = super::prepare_viewport(term, state)?;
        state.install_commands(project(state));
        super::draw(term, state, &mut self.frame, layout)
    }
}

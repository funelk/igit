//! Host-owned prompts translate answers into page navigation or search state.
use super::{Application, Error, PromptParams, Result, Term};
use crate::view_model::page::SearchDirection;

impl Application {
    pub(super) fn prompt_search(
        &mut self,
        term: &mut Term,
        direction: SearchDirection,
    ) -> Result<()> {
        let prompt = match direction {
            SearchDirection::Forward => "Search",
            SearchDirection::Backward => "Search backward",
        };

        let query = match self.prompt(
            term,
            &PromptParams {
                prompt,
                ..Default::default()
            },
        ) {
            Ok(query) if query.is_empty() => {
                self.page_mut().clear_search();
                return Ok(());
            }
            Ok(query) => query,
            Err(Error::PromptAborted) => {
                self.page_mut().clear_search();
                return Ok(());
            }
            Err(err) => return Err(err),
        };

        self.page_mut().search(&query, direction)
    }
}

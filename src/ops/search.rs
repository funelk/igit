use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::{view_model::document::item::ItemData, view_model::page::SearchDirection};

pub(crate) struct Search;
impl OpTrait for Search {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::Search(SearchDirection::Forward))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Search".into()
    }
}

pub(crate) struct SearchBackward;
impl OpTrait for SearchBackward {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::Search(SearchDirection::Backward))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Search backward".into()
    }
}

pub(crate) struct SearchNext;
impl OpTrait for SearchNext {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| page.search_repeat(false)))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Next match".into()
    }
}

pub(crate) struct SearchPrevious;
impl OpTrait for SearchPrevious {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| page.search_repeat(true)))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Previous match".into()
    }
}

pub(crate) struct SearchClear;
impl OpTrait for SearchClear {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.clear_search();
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Cancel search".into()
    }
}

use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::view_model::document::item::ItemData;

pub(crate) struct ShowRefs;
impl OpTrait for ShowRefs {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::ShowRefs)
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        if state.background_loading {
            "Refs"
        } else {
            "Show Refs"
        }
        .into()
    }
}

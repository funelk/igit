//! Immutable command presentation for one frame.
pub(crate) mod context_actions;
pub(crate) mod presentation;
use crate::ops::command::Op;
use crossterm::event::{KeyCode, KeyModifiers};
use std::collections::BTreeMap;

pub(crate) struct CommandInfo {
    pub label: String,
    pub targeted: bool,
    pub document_available: bool,
    pub workflow_available: bool,
}
#[derive(Clone)]
pub(crate) struct CommandHint {
    pub title: String,
    pub key: String,
    pub keys: Vec<(KeyModifiers, KeyCode)>,
    pub op: Op,
    pub enabled: bool,
}
#[derive(Default)]
pub(crate) struct CommandPresentation {
    pub entries: BTreeMap<Op, CommandInfo>,
    pub context_actions: Vec<CommandHint>,
    pub workflow_target: Vec<String>,
}
impl CommandPresentation {
    /// The terminal adapter requests projection after viewport preparation.
    /// Missing entries are a composition error, never a reason to invoke handlers in UI.
    pub fn get(&self, op: &Op) -> &CommandInfo {
        self.entries
            .get(op)
            .expect("command metadata must be projected before drawing")
    }
}

impl<'a> From<&'a crate::view_model::TuiViewModel> for crate::ops::CommandContext<'a> {
    fn from(state: &'a crate::view_model::TuiViewModel) -> Self {
        let page = state.page();
        Self {
            selected: &page.get_selected_item().data,
            target: state.action_target(),
            legacy_ui: state.config().general.legacy_ui,
            background_loading: state.config().general.background_loading,
            collapsed: page.is_collapsed(page.get_selected_item()),
            full_diff: page.full_diff(),
            line_numbers: page.line_numbers,
            wrap_lines: page.wrap_lines,
            side_by_side: page.side_by_side,
            groups: page.command_groups(),
        }
    }
}

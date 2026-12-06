//! Immutable command-label inputs. No application state, view-model aggregate, terminal or service access.
use crate::view_model::document::item::ItemData;

pub(crate) struct CommandContext<'a> {
    pub(crate) selected: &'a ItemData,
    pub(crate) target: &'a ItemData,
    pub(crate) legacy_ui: bool,
    pub(crate) background_loading: bool,
    pub(crate) collapsed: bool,
    pub(crate) full_diff: bool,
    pub(crate) line_numbers: bool,
    pub(crate) wrap_lines: bool,
    pub(crate) side_by_side: bool,
    pub(crate) groups: [Option<&'static str>; 5],
}

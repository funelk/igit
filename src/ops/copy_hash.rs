use super::{Action, OpTrait};
use crate::{ops::CommandContext, view_model::document::item::ItemData};

pub(crate) struct CopyHash;
impl OpTrait for CopyHash {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let (text, label) = copy_text(target)?;
        Some(Action::CopyText { text, label })
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        match state.selected {
            ItemData::Reference {
                kind: crate::repository::refs::Reference::Tag(_),
                ..
            } => "Copy tag",
            ItemData::Reference { .. }
            | ItemData::Header(crate::view_model::document::item::SectionHeader::OnBranch(_)) => {
                "Copy branch"
            }
            _ => "Copy hash",
        }
        .into()
    }
}

pub(crate) fn copy_text(target: &ItemData) -> Option<(String, &'static str)> {
    match target {
        ItemData::Commit { oid, .. } => Some((oid.clone(), "Commit hash")),
        ItemData::Reference { kind, .. } => Some((
            kind.shorthand().to_owned(),
            if matches!(kind, crate::repository::refs::Reference::Tag(_)) {
                "Tag name"
            } else {
                "Branch name"
            },
        )),
        ItemData::Header(crate::view_model::document::item::SectionHeader::OnBranch(name)) => {
            Some((name.clone(), "Branch name"))
        }
        _ => None,
    }
}

use super::{
    Action, OpTrait,
    network::{NetworkDestination, NetworkVerb, configured},
};
use crate::{
    ops::CommandContext,
    ops::command::arg::Arg,
    repository::git::remote::{get_push_remote, get_upstream_shortname},
    view_model::document::item::ItemData,
};
pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_flag("--force-with-lease", "Force with lease", false),
        Arg::new_flag("--force", "Force", false),
        Arg::new_flag("--no-verify", "Disable hooks", false),
        Arg::new_flag("--dry-run", "Dry run", false),
    ]
}

pub(crate) struct PushToPushRemote;
impl OpTrait for PushToPushRemote {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(
            NetworkVerb::Push,
            NetworkDestination::PushRemote,
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Push".into()
    }

    fn display_in(&self, state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        let prefix = if state.legacy_ui {
            ""
        } else {
            "Current branch "
        };
        let description = match get_push_remote(repository) {
            Ok(Some(remote)) => format!("to {remote}"),
            Ok(None) => "pushRemote, setting that".into(),
            Err(e) => format!("error: {e}"),
        };
        format!("{prefix}{description}")
    }
}
pub(crate) struct PushToUpstream;
impl OpTrait for PushToUpstream {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(NetworkVerb::Push, NetworkDestination::Upstream))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Push".into()
    }

    fn display_in(&self, state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        let prefix = if state.legacy_ui {
            ""
        } else {
            "Current branch "
        };
        let description = match get_upstream_shortname(repository) {
            Ok(Some(upstream)) => format!("to {upstream}"),
            Ok(None) => "upstream, setting that".into(),
            Err(e) => format!("error: {e}"),
        };
        format!("{prefix}{description}")
    }
}
pub(crate) struct PushToElsewhere;
impl OpTrait for PushToElsewhere {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(NetworkVerb::Push, NetworkDestination::Elsewhere))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "to elsewhere".into()
    }
}

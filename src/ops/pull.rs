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
    vec![Arg::new_flag("--rebase", "Rebase local commits", false)]
}

pub(crate) struct PullFromPushRemote;
impl OpTrait for PullFromPushRemote {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(
            NetworkVerb::Pull,
            NetworkDestination::PushRemote,
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Pull".into()
    }

    fn display_in(&self, _state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        match get_push_remote(repository) {
            Ok(Some(remote)) => format!("from {remote}"),
            Ok(None) => "pushRemote, setting that".into(),
            Err(e) => format!("error: {e}"),
        }
    }
}
pub(crate) struct PullFromUpstream;
impl OpTrait for PullFromUpstream {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(NetworkVerb::Pull, NetworkDestination::Upstream))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Pull".into()
    }

    fn display_in(&self, _state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        match get_upstream_shortname(repository) {
            Ok(Some(upstream)) => format!("from {upstream}"),
            Ok(None) => "upstream, setting that".into(),
            Err(e) => format!("error: {e}"),
        }
    }
}
pub(crate) struct PullFromElsewhere;
impl OpTrait for PullFromElsewhere {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(NetworkVerb::Pull, NetworkDestination::Elsewhere))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "from elsewhere".into()
    }
}

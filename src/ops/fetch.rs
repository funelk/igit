use super::{
    Action, OpTrait,
    network::{NetworkDestination, NetworkVerb, configured},
};
use crate::{
    ops::CommandContext,
    ops::command::arg::Arg,
    repository::git::remote::{get_push_remote, get_upstream_remote},
    view_model::document::item::ItemData,
};
use std::process::Command;
pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_flag("--prune", "Prune deleted branches", false),
        Arg::new_flag("--tags", "Fetch all tags", false),
    ]
}

pub(crate) struct FetchAll;
impl OpTrait for FetchAll {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::background(
            Some(crate::ops::command::Menu::Fetch),
            |args| {
                let mut cmd = Command::new("git");
                cmd.args(["fetch", "--all", "--jobs", "10"]).args(args);
                cmd
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "from all remotes".into()
    }
}
pub(crate) struct FetchElsewhere;
impl OpTrait for FetchElsewhere {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(
            NetworkVerb::Fetch,
            NetworkDestination::Elsewhere,
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "from elsewhere".into()
    }
}
pub(crate) struct FetchPushRemote;
impl OpTrait for FetchPushRemote {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(
            NetworkVerb::Fetch,
            NetworkDestination::PushRemote,
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Fetch".into()
    }

    fn display_in(&self, state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        let prefix = if state.legacy_ui {
            ""
        } else {
            "Current branch "
        };
        let description = match get_push_remote(repository) {
            Ok(Some(remote)) => format!("from {remote}"),
            Ok(None) => "from pushRemote, setting that".into(),
            Err(e) => format!("error: {e}"),
        };
        format!("{prefix}{description}")
    }
}
pub(crate) struct FetchUpstream;
impl OpTrait for FetchUpstream {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(configured(NetworkVerb::Fetch, NetworkDestination::Upstream))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Fetch".into()
    }

    fn display_in(&self, state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        let prefix = if state.legacy_ui {
            ""
        } else {
            "Current branch "
        };
        let description = match get_upstream_remote(repository) {
            Ok(Some(upstream)) => format!("from {upstream}"),
            Ok(None) => "from upstream, setting that".into(),
            Err(e) => format!("error: {e}"),
        };
        format!("{prefix}{description}")
    }
}

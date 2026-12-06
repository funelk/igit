use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::repository::revision::Revision;
use crate::{
    ops::command::arg::{Arg, any_regex, positive_number},
    view_model::document::item::ItemData,
};

/// Default for `-n`, like magit's default log buffer arguments.
pub(crate) const DEFAULT_LIMIT: u32 = 256;

pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_arg(
            "-n",
            "Limit number of commits",
            Some(|| DEFAULT_LIMIT),
            positive_number,
        ),
        Arg::new_arg("--grep", "Search messages", None, any_regex),
    ]
}

pub(crate) struct LogCurrent;
impl OpTrait for LogCurrent {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::ShowHistory {
            scope: crate::repository::history::HistoryScope::Head,
            graph: false,
        })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "current".into()
    }
}

pub(crate) struct LogOther;
impl OpTrait for LogOther {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::PromptHistory(
            target.rev().map(|rev| rev.shorthand().to_owned()),
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "other".into()
    }
}

pub(crate) struct LogLocalBranches;
impl OpTrait for LogLocalBranches {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::ShowHistory {
            scope: crate::repository::history::HistoryScope::Local,
            graph: false,
        })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "local branches".into()
    }
}

pub(crate) struct LogAllBranches;
impl OpTrait for LogAllBranches {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::ShowHistory {
            scope: crate::repository::history::HistoryScope::Branches,
            graph: false,
        })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "all branches".into()
    }
}

pub(crate) struct LogAllRefs;
impl OpTrait for LogAllRefs {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::ShowHistory {
            scope: crate::repository::history::HistoryScope::Refs,
            graph: false,
        })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "all refs".into()
    }
}

pub(crate) struct Graph(pub bool);
impl OpTrait for Graph {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        use crate::repository::history::HistoryScope;
        let scope = if self.0 {
            HistoryScope::Branches
        } else {
            match target.rev() {
                Some(Revision::Ref(reference)) => {
                    HistoryScope::Selected(reference.to_full_refname())
                }
                Some(Revision::Commit(oid)) => HistoryScope::Selected(oid),
                _ => HistoryScope::Head,
            }
        };
        Some(Action::ShowHistory { scope, graph: true })
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        if self.0 {
            "Graph all branches"
        } else {
            "Graph selected / HEAD"
        }
        .into()
    }
}

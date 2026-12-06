//! Runtime menu/workflow state and captured command arguments/target.
use crate::ops::command::{Menu, arg};
use std::{borrow::Cow, collections::BTreeMap, ffi::OsString};

pub(crate) struct PendingMenu {
    pub menu: Menu,
    pub is_hidden: bool,
    pub(crate) target: Option<crate::view_model::document::item::ItemData>,
    pub(crate) args: BTreeMap<Cow<'static, str>, arg::Arg>,
}

impl PendingMenu {
    pub fn args(&self) -> Vec<OsString> {
        self.args
            .iter()
            .filter(|&(_k, arg)| arg.is_active())
            .map(|(_, v)| v.get_cli_token().into())
            .collect()
    }
}

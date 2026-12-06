//! Git revision identity shared by queries and commands.
use crate::{Result, error::Error};
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Revision {
    Ref(Ref),
    Commit(String),
}

impl TryFrom<&git2::Reference<'_>> for Revision {
    type Error = Error;
    fn try_from(reference: &git2::Reference<'_>) -> Result<Self> {
        let shorthand = String::from_utf8_lossy(reference.shorthand_bytes()).to_string();

        if reference.is_branch() {
            Ok(Revision::Ref(Ref::Head(shorthand)))
        } else if reference.is_tag() {
            Ok(Revision::Ref(Ref::Tag(shorthand)))
        } else if reference.is_remote() {
            Ok(Revision::Ref(Ref::Remote(shorthand)))
        } else {
            let commit = reference.peel_to_commit().map_err(Error::ReadOid)?;
            Ok(Revision::Commit(commit.id().to_string()))
        }
    }
}

impl Revision {
    pub(crate) fn shorthand(&self) -> &str {
        match self {
            Revision::Ref(r) => r.shorthand(),
            Revision::Commit(c) => c,
        }
    }
}

use super::refs::Reference as Ref;

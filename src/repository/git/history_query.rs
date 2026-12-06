//! Synchronous CLI compatibility queries returning repository values only.
use crate::repository::{
    history::{HistoryEntry, StashEntry},
    refs::Reference as Ref,
};
use crate::{Result, error::Error};
use git2::{Oid, Repository};
use regex::Regex;

pub(crate) fn stash_list(repo: &Repository, limit: usize) -> Result<Vec<StashEntry>> {
    Ok(repo
        .reflog("refs/stash")
        .map_err(Error::StashList)?
        .iter()
        .enumerate()
        .take(limit)
        .map(|(index, entry)| StashEntry {
            oid: entry.id_new(),
            index,
            message: entry.message().ok().flatten().unwrap_or("").to_string(),
        })
        .collect())
}

pub(crate) fn log(
    repo: &Repository,
    limit: usize,
    rev: Option<Oid>,
    msg_regex: Option<Regex>,
) -> Result<Option<Vec<Result<HistoryEntry, String>>>> {
    let mut revwalk = repo.revwalk().map_err(Error::ReadLog)?;
    if let Some(r) = rev {
        revwalk.push(r).map_err(Error::ReadLog)?;
    } else if revwalk.push_head().is_err() {
        return Ok(None);
    }

    let references: Vec<_> = repo
        .references()
        .map_err(Error::ReadLog)?
        .filter_map(Result::ok)
        .filter_map(|reference| {
            match (reference.peel_to_commit(), Ref::from_reference(&reference)) {
                (Ok(target), Some(ref_kind)) => Some((target, ref_kind)),
                _ => None,
            }
        })
        .collect();

    let items = revwalk
        .map(|oid_result| -> Result<Option<HistoryEntry>> {
            let oid = oid_result.map_err(Error::ReadLog)?;
            let commit = repo.find_commit(oid).map_err(Error::ReadLog)?;

            let short_id = commit.as_object().short_id().map_err(Error::ReadOid)?;
            let short_id = String::from_utf8_lossy(&short_id).to_string();

            if let Some(re) = &msg_regex
                && !re.is_match(commit.message().unwrap_or(""))
            {
                return Ok(None);
            }

            let associated_references: Vec<_> = references
                .iter()
                .filter(|(commit, _)| commit.id() == oid)
                .map(|(_, reference)| reference.clone())
                .collect();

            Ok(Some(crate::repository::history::HistoryEntry {
                commit: super::commit_summary(&commit, short_id, usize::MAX, usize::MAX),
                associated_references,
                parents: commit.parent_ids().map(|id| id.to_string()).collect(),
            }))
        })
        .filter_map(|result| match result {
            Ok(item) => item.map(Ok),
            Err(err) => Some(Err(err.to_string())),
        })
        .take(limit)
        .collect();

    Ok(Some(items))
}

//! Document projection for synchronous CLI compatibility queries.
use crate::view_model::document::{Item, hash, item::ItemData};
use crate::{Result, repository::git::history_query};
use git2::{Oid, Repository};
use regex::Regex;

pub(crate) fn stash_list(repo: &Repository, limit: usize) -> Result<Vec<Item>> {
    Ok(history_query::stash_list(repo, limit)?
        .into_iter()
        .map(|entry| Item {
            id: hash(entry.oid),
            depth: 1,
            data: ItemData::Stash {
                message: entry.message,
                stash_ref: format!("stash@{{{}}}", entry.index),
                id: entry.index,
            },
            ..Default::default()
        })
        .collect())
}

pub(crate) fn log(
    repo: &Repository,
    limit: usize,
    rev: Option<Oid>,
    msg_regex: Option<Regex>,
) -> Result<Vec<Item>> {
    let Some(rows) = history_query::log(repo, limit, rev, msg_regex)? else {
        return Ok(vec![]);
    };
    let items: Vec<_> = rows
        .into_iter()
        .map(|row| {
            match row.and_then(|entry| {
                git2::Oid::from_str(&entry.oid)
                    .map(|oid| (oid, entry))
                    .map_err(|e| e.to_string())
            }) {
                Ok((oid, entry)) => {
                    let references = entry.associated_references;
                    let entry = entry.commit;
                    Item {
                        id: hash(oid),
                        depth: 1,
                        data: ItemData::Commit {
                            graph: String::new(),
                            oid: entry.oid.to_string(),
                            short_id: entry.short_id,
                            associated_references: references,
                            summary: entry.summary,
                            author: entry.author,
                            age: crate::view_model::format::short_age(entry.authored_at),
                        },
                        ..Default::default()
                    }
                }
                Err(error) => Item {
                    id: hash(&error),
                    data: ItemData::Error(error),
                    ..Default::default()
                },
            }
        })
        .collect();
    if items.is_empty() {
        Ok(vec![Item {
            data: ItemData::Raw("No commits found".into()),
            ..Default::default()
        }])
    } else {
        Ok(items)
    }
}

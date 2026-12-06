use crate::view_model::page::PageViewModel;
use crate::{
    Result, config::Config, repository::git::tree, view_model::document::Item,
    view_model::document::item::ItemData,
};
use git2::{Oid, Repository};
use regex::Regex;
use std::{rc::Rc, sync::Arc};

pub(crate) fn create(
    layout: std::rc::Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    repo: Rc<Repository>,
    size: (u16, u16),
    limit: usize,
    revs: Vec<Oid>,
    msg_regex: Option<Regex>,
) -> Result<PageViewModel> {
    PageViewModel::new(
        layout,
        Arc::clone(&config),
        size,
        Box::new(move || {
            // Without explicit roots the tree is rooted at HEAD.
            let roots = if revs.is_empty() {
                match repo.head().and_then(|reference| reference.peel_to_commit()) {
                    Ok(commit) => vec![commit.id()],
                    Err(_) => vec![],
                }
            } else {
                revs.clone()
            };

            let rows = tree::tree_roots(&repo, limit, &roots, msg_regex.clone())?;

            if rows.is_empty() {
                // A message filter that matched nothing gets a hint; an
                // empty repo (no HEAD) does not.
                if msg_regex.is_some() {
                    Ok(vec![Item {
                        data: ItemData::Raw("No commits found".to_string()),
                        ..Default::default()
                    }])
                } else {
                    Ok(vec![])
                }
            } else {
                Ok(rows
                    .into_iter()
                    .enumerate()
                    .map(crate::view_model::graph::row_to_item)
                    .collect())
            }
        }),
    )
}

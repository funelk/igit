use std::{iter, rc::Rc, sync::Arc};

use crate::{
    Result,
    config::Config,
    repository::git,
    view_model::document::item::{ItemData, SectionHeader},
    view_model::document::{self as items, Item, hash},
};

use crate::view_model::page::PageViewModel;

pub(crate) fn create(
    layout: std::rc::Rc<dyn crate::view_model::page::DocumentLayout>,
    config: Arc<Config>,
    repo: std::rc::Rc<git2::Repository>,
    size: (u16, u16),
    reference: String,
    target: Option<(String, u32)>,
) -> Result<PageViewModel> {
    let mut page = PageViewModel::new(
        layout,
        Arc::clone(&config),
        size,
        Box::new(move || {
            let commit = git::show_summary(repo.as_ref(), &reference)?;
            let show = git::show(repo.as_ref(), &reference)?;
            let details = commit.details.lines();

            let id = hash(["commit_section", &commit.hash]);

            Ok(iter::once(Item {
                id,
                depth: 0,
                data: ItemData::Header(SectionHeader::Commit(commit.hash.clone())),
                ..Default::default()
            })
            .chain(details.into_iter().map(|line| Item {
                id: hash(["commit", &commit.hash]),
                depth: 1,
                unselectable: true,
                data: ItemData::Raw(line.to_string()),
                ..Default::default()
            }))
            .chain([items::blank_line()])
            .chain(items::create_diff_items(
                &Rc::new(show.into()),
                id,
                0,
                false,
                Some(commit.hash.clone()),
                false,
            ))
            .collect())
        }),
    )?;

    if let Some((file, line_num)) = target {
        page.select_target(&file, line_num);
    }

    Ok(page)
}

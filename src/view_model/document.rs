pub(crate) mod diff;
use crate::view_model::document::diff::DiffPresentation;
use crate::view_model::document::item::ItemData;
use crate::view_model::syntax as highlight;
use std::iter;
use std::rc::Rc;

pub type ItemId = u64;

pub(crate) struct SubtreePatch {
    pub root: ItemId,
    pub items: Vec<Item>,
}
pub(crate) enum DocumentChange {
    Unchanged,
    Replace(Vec<Item>),
    Subtrees(Vec<SubtreePatch>),
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Item {
    pub(crate) id: ItemId,
    pub(crate) default_collapsed: bool,
    pub(crate) depth: usize,
    pub(crate) unselectable: bool,
    pub(crate) data: ItemData,
}

pub(crate) fn create_diff_items(
    diff: &Rc<DiffPresentation>,
    parent: ItemId,
    depth: usize,
    default_collapsed: bool,
    commit: Option<String>,
    review_blocks: bool,
) -> impl Iterator<Item = Item> + '_ {
    diff.file_diffs
        .iter()
        .enumerate()
        .flat_map(move |(file_i, file_diff)| {
            let number_width = file_diff
                .hunks
                .iter()
                .map(|hunk| {
                    let h = &hunk.header;
                    h.old_line_start
                        .saturating_add(h.old_line_count.saturating_sub(1))
                        .max(
                            h.new_line_start
                                .saturating_add(h.new_line_count.saturating_sub(1)),
                        )
                })
                .max()
                .unwrap_or(1)
                .max(1)
                .ilog10() as usize
                + 1;
            let header = &file_diff.header;
            let mut blocks_by_hunk = vec![vec![]; file_diff.hunks.len()];
            if review_blocks {
                for block in diff.change_blocks(file_i) {
                    blocks_by_hunk[block.hunk].push(block);
                }
            }
            let delta_id = hash((
                parent,
                header.old_file.fmt(&diff.text),
                header.new_file.fmt(&diff.text),
            ));

            iter::once(Item {
                id: delta_id,
                default_collapsed,
                depth,
                data: ItemData::Delta {
                    diff: Rc::clone(diff),
                    file_i,
                    commit: commit.clone(),
                },
                ..Default::default()
            })
            .chain(file_diff.hunks.iter().cloned().enumerate().flat_map(
                move |(hunk_i, _hunk)| {
                    create_hunk_items(
                        Rc::clone(diff),
                        delta_id,
                        file_i,
                        hunk_i,
                        depth + 1,
                        blocks_by_hunk[hunk_i].clone(),
                        number_width,
                    )
                },
            ))
        })
}

fn create_hunk_items(
    diff: Rc<DiffPresentation>,
    delta_id: ItemId,
    file_i: usize,
    hunk_i: usize,
    depth: usize,
    blocks: Vec<crate::repository::diff::ChangeBlock>,
    number_width: usize,
) -> impl Iterator<Item = Item> {
    iter::once(Item {
        id: hash((delta_id, diff.hunk_content(file_i, hunk_i))),
        depth,
        data: ItemData::Hunk {
            diff: Rc::clone(&diff),
            file_i,
            hunk_i,
        },
        ..Default::default()
    })
    .chain(format_diff_hunk_items(
        diff,
        file_i,
        hunk_i,
        depth + 1,
        delta_id,
        blocks,
        number_width,
    ))
}

fn format_diff_hunk_items(
    diff: Rc<DiffPresentation>,
    file_i: usize,
    hunk_i: usize,
    depth: usize,
    delta_id: ItemId,
    blocks: Vec<crate::repository::diff::ChangeBlock>,
    number_width: usize,
) -> Vec<Item> {
    let mut output = Vec::new();
    let mut block_index = 0;
    let header = &diff.file_diffs[file_i].hunks[hunk_i].header;
    let mut old_number = header.old_line_start;
    let mut new_number = header.new_line_start;
    for (line_index, (line_range, line)) in
        highlight::line_range_iterator(diff.hunk_content(file_i, hunk_i)).enumerate()
    {
        while blocks
            .get(block_index)
            .is_some_and(|block| block.lines.end <= line_index)
        {
            block_index += 1;
        }
        let active = blocks
            .get(block_index)
            .filter(|block| block.lines.contains(&line_index));
        if let Some(block) = active
            && block.lines.start == line_index
        {
            let content = diff.hunk_content(file_i, hunk_i)[line_range.start..]
                .split_inclusive('\n')
                .take(block.lines.len())
                .collect::<String>();
            output.push(Item {
                id: hash((delta_id, "change-block", block.number, content)),
                depth,
                data: ItemData::ChangeBlock {
                    diff: diff.clone(),
                    file_i,
                    block: block.clone(),
                },
                ..Item::default()
            });
        }
        let old = matches!(line.as_bytes().first(), Some(b' ' | b'-')).then_some(old_number);
        let new = matches!(line.as_bytes().first(), Some(b' ' | b'+')).then_some(new_number);
        old_number = old_number.saturating_add(u32::from(old.is_some()));
        new_number = new_number.saturating_add(u32::from(new.is_some()));
        output.push(Item {
            id: hash((delta_id, line)),
            unselectable: line.starts_with(' ') || (!blocks.is_empty() && line.starts_with('\\')),
            depth: depth + usize::from(active.is_some()),
            data: ItemData::HunkLine {
                diff: diff.clone(),
                file_i,
                hunk_i,
                line_i: line_index,
                line_range,
                numbers: crate::view_model::document::item::DiffLineNumbers {
                    old,
                    new,
                    width: number_width,
                },
            },
            ..Item::default()
        });
    }
    output
}

pub(crate) fn blank_line() -> Item {
    Item {
        depth: 0,
        unselectable: true,
        ..Default::default()
    }
}

pub(crate) use crate::utils::identity::hash;

pub(crate) mod item;
